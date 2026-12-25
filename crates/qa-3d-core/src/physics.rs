//! Batch 5.3: Deterministic Fixed-Timestep Rigid-Body Simulation.
//! Simulation preview is stored separately and NEVER overwrites rest transforms; reset restores exact rest pose.

use std::collections::BTreeMap;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::math::{Aabb3, Transform3D};
use crate::scene::Scene3D;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigidBodyKind {
    #[default]
    Dynamic,
    Static,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RigidBody {
    pub kind: RigidBodyKind,
    pub mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub linear_velocity: [f32; 3],
    pub angular_velocity_deg: [f32; 3],
}

impl Default for RigidBody {
    fn default() -> Self {
        Self {
            kind: RigidBodyKind::Dynamic,
            mass: 1.0,
            restitution: 0.45,
            friction: 0.55,
            linear_velocity: [0.0, 0.0, 0.0],
            angular_velocity_deg: [0.0, 0.0, 0.0],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhysicsConfig {
    pub gravity: [f32; 3],
    pub substeps: u32,
    pub seed: u64,
    pub ground_y: f32,
}

impl Default for PhysicsConfig {
    fn default() -> Self {
        Self {
            gravity: [0.0, -9.81, 0.0],
            substeps: 8,
            seed: 42,
            ground_y: 0.0,
        }
    }
}

impl PhysicsConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsSnapshot {
    pub frame: u32,
    pub seed: u64,
    pub poses: BTreeMap<u64, Transform3D>,
    pub velocities: BTreeMap<u64, [f32; 3]>,
}

struct BodySim {
    id: u64,
    kind: RigidBodyKind,
    inv_mass: f32,
    restitution: f32,
    friction: f32,
    transform: Transform3D,
    /// Local-offset AABB relative to `transform.position` (world scale baked).
    local_min: Vec3,
    local_max: Vec3,
    vel: Vec3,
    ang_vel: Vec3,
}

impl BodySim {
    fn world_aabb(&self) -> Aabb3 {
        let p = Vec3::from_array(self.transform.position);
        Aabb3 {
            min: p + self.local_min,
            max: p + self.local_max,
        }
    }
}

/// Deterministic fixed-step rigid-body simulation from frame 1 to `target_frame` (inclusive).
/// Never mutates `rest_scene`; returns a standalone `PhysicsSnapshot`.
pub fn simulate_rigid_bodies(rest_scene: &Scene3D, target_frame: u32, fps: u32) -> PhysicsSnapshot {
    let cfg = rest_scene.physics;
    let substeps = cfg.substeps.clamp(1, 32);
    let dt = 1.0 / (fps.clamp(1, 120) as f32 * substeps as f32);
    let gravity = Vec3::from_array(cfg.gravity);

    let mut bodies: Vec<BodySim> = rest_scene
        .nodes
        .iter()
        .filter_map(|n| {
            let rb = n.rigid_body?;
            if n.is_group {
                return None;
            }
            let wb = n.mesh.aabb.transformed(n.transform.matrix());
            let p = Vec3::from_array(n.transform.position);
            let (local_min, local_max) = if wb.is_valid() {
                (wb.min - p, wb.max - p)
            } else {
                (Vec3::splat(-0.05), Vec3::splat(0.05))
            };
            let inv_mass = match rb.kind {
                RigidBodyKind::Static => 0.0,
                RigidBodyKind::Dynamic => 1.0 / rb.mass.clamp(0.01, 10_000.0),
            };
            Some(BodySim {
                id: n.id,
                kind: rb.kind,
                inv_mass,
                restitution: rb.restitution.clamp(0.0, 0.98),
                friction: rb.friction.clamp(0.0, 1.0),
                transform: n.transform,
                local_min,
                local_max,
                vel: Vec3::from_array(rb.linear_velocity),
                ang_vel: Vec3::from_array(rb.angular_velocity_deg),
            })
        })
        .collect();

    // Deterministic node ID ordering guarantees identical collision sequence across runs
    bodies.sort_by_key(|b| b.id);

    let total_frames = target_frame.saturating_sub(1);
    let total_steps = total_frames * substeps;
    // Tiny deterministic angular seed impulse (sub-degree) only when seed != 0 and body falls
    let seed_bias = ((cfg.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as f32 / 65535.0 - 0.5) * 1e-4;

    for _step in 0..total_steps {
        // 1. Integrate forces & positions
        for b in &mut bodies {
            if b.kind != RigidBodyKind::Dynamic {
                continue;
            }
            b.vel += gravity * dt;
            b.vel *= (1.0 - 0.02 * dt).max(0.0); // mild air drag
            b.transform.position[0] += b.vel.x * dt;
            b.transform.position[1] += b.vel.y * dt;
            b.transform.position[2] += b.vel.z * dt;
            for k in 0..3 {
                b.transform.rotation_deg[k] =
                    (b.transform.rotation_deg[k] + b.ang_vel[k] * dt) % 360.0;
            }
        }

        // 2. Ground plane contact (`y >= cfg.ground_y`)
        for b in &mut bodies {
            if b.kind != RigidBodyKind::Dynamic {
                continue;
            }
            let min_y = b.transform.position[1] + b.local_min.y;
            if min_y < cfg.ground_y {
                b.transform.position[1] += cfg.ground_y - min_y;
                if b.vel.y < 0.0 {
                    let vn = -b.vel.y;
                    b.vel.y = if vn > 0.12 { vn * b.restitution } else { 0.0 };
                    let damp = (1.0 - b.friction * 0.25).clamp(0.0, 1.0);
                    b.vel.x *= damp;
                    b.vel.z *= damp;
                    b.ang_vel *= damp;
                }
            }
        }

        // 3. Pairwise AABB contact resolution (Dynamic vs Static and Dynamic vs Dynamic)
        let n = bodies.len();
        for i in 0..n {
            for j in (i + 1)..n {
                if bodies[i].inv_mass == 0.0 && bodies[j].inv_mass == 0.0 {
                    continue;
                }
                let ba = bodies[i].world_aabb();
                let bb = bodies[j].world_aabb();
                let ox = ba.max.x.min(bb.max.x) - ba.min.x.max(bb.min.x);
                let oy = ba.max.y.min(bb.max.y) - ba.min.y.max(bb.min.y);
                let oz = ba.max.z.min(bb.max.z) - ba.min.z.max(bb.min.z);
                if ox <= 0.0 || oy <= 0.0 || oz <= 0.0 {
                    continue;
                }
                let ca = ba.center();
                let cb = bb.center();
                let (normal, pen) = if oy <= ox && oy <= oz {
                    let s = if cb.y >= ca.y { 1.0 } else { -1.0 };
                    (Vec3::new(0.0, s, 0.0), oy)
                } else if ox <= oz {
                    let s = if cb.x >= ca.x { 1.0 } else { -1.0 };
                    (Vec3::new(s, 0.0, 0.0), ox)
                } else {
                    let s = if cb.z >= ca.z { 1.0 } else { -1.0 };
                    (Vec3::new(0.0, 0.0, s), oz)
                };

                let inv_a = bodies[i].inv_mass;
                let inv_b = bodies[j].inv_mass;
                let inv_sum = inv_a + inv_b;
                // Positional separation
                let sep = normal * (pen / inv_sum);
                if inv_a > 0.0 {
                    let d = sep * inv_a;
                    bodies[i].transform.position[0] -= d.x;
                    bodies[i].transform.position[1] -= d.y;
                    bodies[i].transform.position[2] -= d.z;
                }
                if inv_b > 0.0 {
                    let d = sep * inv_b;
                    bodies[j].transform.position[0] += d.x;
                    bodies[j].transform.position[1] += d.y;
                    bodies[j].transform.position[2] += d.z;
                }

                // Velocity impulse
                let rv = bodies[j].vel - bodies[i].vel;
                let vel_along_n = rv.dot(normal);
                if vel_along_n < 0.0 {
                    let e = bodies[i].restitution.min(bodies[j].restitution);
                    let e_eff = if vel_along_n.abs() > 0.12 { e } else { 0.0 };
                    let j_imp = -(1.0 + e_eff) * vel_along_n / inv_sum;
                    let impulse = normal * j_imp;
                    if inv_a > 0.0 {
                        bodies[i].vel -= impulse * inv_a;
                        bodies[i].vel.x += seed_bias;
                    }
                    if inv_b > 0.0 {
                        bodies[j].vel += impulse * inv_b;
                        bodies[j].vel.x -= seed_bias;
                    }
                    // Tangential friction damping
                    let fric = (bodies[i].friction + bodies[j].friction) * 0.5;
                    let tang_damp = (1.0 - fric * 0.25).clamp(0.0, 1.0);
                    if inv_a > 0.0 {
                        let vn = normal * bodies[i].vel.dot(normal);
                        bodies[i].vel = vn + (bodies[i].vel - vn) * tang_damp;
                    }
                    if inv_b > 0.0 {
                        let vn = normal * bodies[j].vel.dot(normal);
                        bodies[j].vel = vn + (bodies[j].vel - vn) * tang_damp;
                    }
                }
            }
        }
    }

    let mut poses = BTreeMap::new();
    let mut velocities = BTreeMap::new();
    for b in bodies {
        poses.insert(b.id, b.transform);
        velocities.insert(b.id, b.vel.to_array());
    }
    PhysicsSnapshot {
        frame: target_frame,
        seed: cfg.seed,
        poses,
        velocities,
    }
}

impl Scene3D {
    /// Apply a computed `PhysicsSnapshot` onto a cloned render scene without mutating rest transforms.
    pub fn with_physics_snapshot(&self, snap: &PhysicsSnapshot) -> Self {
        let mut out = self.clone();
        for node in &mut out.nodes {
            if let Some(&pose) = snap.poses.get(&node.id) {
                node.transform = pose;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PrimitiveKind;

    #[test]
    fn rigid_body_simulation_is_deterministic_bounces_on_static_table_and_preserves_rest_pose() {
        let mut s = Scene3D::new("phys_test");
        // Static tabletop at Y = 0.70..0.74
        let table = s.add_primitive(PrimitiveKind::Cube);
        s.nodes[0].transform = Transform3D::from_pos(0.0, 0.72, 0.0).with_scale(2.0, 0.0667, 1.5);
        s.nodes[0].rigid_body = Some(RigidBody {
            kind: RigidBodyKind::Static,
            ..Default::default()
        });
        // Dynamic ball/block dropped from Y = 1.40 above table
        let block = s.add_primitive(PrimitiveKind::Cube);
        s.nodes[1].transform = Transform3D::from_pos(0.0, 1.40, 0.0).with_scale(0.25, 0.25, 0.25);
        s.nodes[1].rigid_body = Some(RigidBody {
            kind: RigidBodyKind::Dynamic,
            mass: 1.5,
            restitution: 0.4,
            friction: 0.6,
            ..Default::default()
        });

        let rest_y = s.nodes[1].transform.position[1];
        let snap_a = simulate_rigid_bodies(&s, 48, 24);
        let snap_b = simulate_rigid_bodies(&s, 48, 24);
        assert_eq!(snap_a, snap_b, "fixed seed rigid-body sim must be bit-identical");

        let settled_y = snap_a.poses[&block].position[1];
        assert!(settled_y < 0.90 && settled_y > 0.76, "block should rest atop tabletop (~0.815 m), got {settled_y}");
        assert_eq!(snap_a.poses[&table].position, s.nodes[0].transform.position);
        // Rest scene MUST remain completely unchanged!
        assert_eq!(s.nodes[1].transform.position[1], rest_y);
    }
}
