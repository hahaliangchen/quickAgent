//! Deterministic, paired camera and finite-angle sun samples. Each completed pair
//! has zero centroid; the two disks use different radii and rotations.
use glam::{Mat4, Vec2, Vec3};

pub const PREVIEW_SAMPLES: u32 = 16;
pub const EXPORT_SAMPLES: u32 = 32;

#[derive(Clone, Copy, Default)]
pub(super) struct Sample {
    pub index: u32,
    camera: Vec2,
    light: Vec2,
}

impl Sample {
    pub fn new(index: u32) -> Self {
        if index == 0 {
            return Self::default(); // unjittered interaction frame, never part of history
        }
        let pair = (index - 1) / 2;
        let sign = if index % 2 == 1 { 1.0 } else { -1.0 };
        let disk = |n: u32, rotation: f32| {
            let r2 = n.reverse_bits() as f32 / 4294967296.0;
            Vec2::from_angle(rotation * pair as f32) * (sign * r2.sqrt())
        };
        Self {
            index,
            camera: disk(pair + 1, 2.3999631) * 0.5,
            light: disk((pair ^ (pair >> 1)) + 1, 1.30258),
        }
    }

    pub fn jitter(self, width: u32, height: u32) -> Mat4 {
        // A clip-space translation multiplies the offset by w in perspective too.
        let xy = self.camera * 2.0 / Vec2::new(width as f32, height as f32);
        Mat4::from_translation(xy.extend(0.0))
    }

    pub fn sun(self, direction: Vec3, diameter_deg: f32) -> Vec3 {
        let radius = (diameter_deg.clamp(0.0, 12.0).to_radians() * 0.5).tan();
        if self.index == 0 || radius == 0.0 {
            return direction;
        }
        let Some(axis) = direction.try_normalize() else { return Vec3::ZERO };
        let (u, v) = axis.any_orthonormal_pair();
        (axis + radius * (u * self.light.x + v * self.light.y)).normalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_pairs_and_bounded_sun() {
        assert_eq!(Sample::new(0).jitter(10, 10), Mat4::IDENTITY);
        for i in (1..=EXPORT_SAMPLES).step_by(2) {
            let a = Sample::new(i);
            let b = Sample::new(i + 1);
            assert_eq!(a.camera, -b.camera);
            assert_eq!(a.light, -b.light);
            assert!(a.camera.length() < 0.5 && a.camera.length() > 0.0);
            let sun = a.sun(Vec3::Y, 6.0);
            assert!(sun.is_normalized() && sun.y >= 3.0f32.to_radians().cos());
            assert_eq!(a.sun(Vec3::Y, 0.0), Vec3::Y);
            assert_eq!(a.sun(Vec3::ZERO, 3.0), Vec3::ZERO);
        }
    }
}
