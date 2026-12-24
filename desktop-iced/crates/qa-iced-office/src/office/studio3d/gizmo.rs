//! Screen-space handles share exactly the same projected geometry for drawing and picking.
use iced::widget::canvas::{Frame, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Size, Vector};
use qa_3d_core::{Axis, Camera3D, Channel, Edit, Transform3D};
use std::f32::consts::TAU;

const RADIUS: f32 = 78.0;
const SEGMENTS: usize = 72;

#[derive(Clone, Copy, Debug)]
pub(super) struct Gizmo {
    pub camera: Camera3D,
    pub transform: Transform3D,
    pub channel: Channel,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Handle {
    pub axis: Axis,
    channel: Channel,
    center: Point,
    u: Vector,
    v: Vector,
    pixels_per_meter: f32,
    depth_slope: f32,
}

fn dot(a: Vector, b: Vector) -> f32 {
    a.x * b.x + a.y * b.y
}
fn cross(a: Vector, b: Vector) -> f32 {
    a.x * b.y - a.y * b.x
}
fn length(a: Vector) -> f32 {
    dot(a, a).sqrt()
}
fn unit(a: Vector) -> Vector {
    a * length(a).max(0.001).recip()
}

impl Gizmo {
    fn handles(self, image: Rectangle) -> impl Iterator<Item = Handle> {
        let aspect = image.width / image.height.max(1.0);
        let projection = self.camera.view_proj(aspect);
        let mut frame = self.transform;
        frame.scale = [1.0; 3];
        let pivot = frame.matrix().w_axis;
        let clip = projection * pivot;
        let center = Point::new(
            image.x + (1.0 + clip.x / clip.w) * image.width * 0.5,
            image.y + (1.0 - clip.y / clip.w) * image.height * 0.5,
        );
        let visible = clip.w > 0.0 && clip.z >= 0.0 && clip.z <= clip.w && image.contains(center);
        Axis::ALL.into_iter().filter_map(move |axis| {
            if !visible {
                return None;
            }
            // Euler YXZ: rotate Y in world space, X after Y, and Z after YX.
            let mut basis = frame;
            match self.channel {
                Channel::Position => basis.rotation_deg = [0.0; 3],
                Channel::Rotation => {
                    basis.rotation_deg[2] = 0.0;
                    if axis != Axis::Z {
                        basis.rotation_deg[0] = 0.0;
                    }
                    if axis == Axis::Y {
                        basis.rotation_deg[1] = 0.0;
                    }
                }
                Channel::Scale => {}
            }
            let axes = projection * basis.matrix();
            let derivative = |i: usize| {
                let d = axes.col(i % 3);
                Vector::new(
                    (d.x - clip.x * d.w / clip.w) * image.width,
                    -(d.y - clip.y * d.w / clip.w) * image.height,
                ) * (0.5 / clip.w)
            };
            let i = axis as usize;
            let dir = derivative(i);
            let ppm = length(dir);
            let (u, v) = if self.channel == Channel::Rotation {
                let a = derivative(i + 1);
                let b = derivative(i + 2);
                let scale = RADIUS / length(a).max(length(b)).max(0.001);
                let (mut u, mut v) = (a * scale, b * scale);
                // Keep edge-on rings pickable at standard front/top/side views.
                if cross(u, v).abs() < 0.12 * RADIUS * RADIUS {
                    let sign = if cross(u, v) < 0.0 { -1.0 } else { 1.0 };
                    if length(u) > length(v) {
                        v = unit(u) * dot(unit(u), v) + Vector::new(-u.y, u.x) * (0.12 * sign);
                    } else {
                        u = unit(v) * dot(unit(v), u) + Vector::new(v.y, -v.x) * (0.12 * sign);
                    }
                }
                (u, v)
            } else {
                let perpendicular =
                    self.camera.proj_matrix(aspect).y_axis.y * image.height * 0.5 / clip.w;
                if ppm < 0.08 * perpendicular || ppm < 0.001 {
                    return None;
                }
                (unit(dir) * RADIUS, Vector::ZERO)
            };
            Some(Handle {
                axis,
                channel: self.channel,
                center,
                u,
                v,
                pixels_per_meter: ppm,
                depth_slope: axes.col(i).w / clip.w,
            })
        })
    }

    pub fn hit(self, image: Rectangle, cursor: Point) -> Option<Handle> {
        self.handles(image)
            .map(|h| (h.distance(cursor), h))
            .filter(|(d, _)| *d < 9.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, h)| h)
    }

    pub fn draw(self, frame: &mut Frame, image: Rectangle, active: Option<Axis>) {
        for handle in self.handles(image) {
            handle.draw(frame, active == Some(handle.axis));
        }
    }
}

impl Handle {
    fn ring(self, i: usize) -> Point {
        let (s, c) = (TAU * i as f32 / SEGMENTS as f32).sin_cos();
        self.center + self.u * c + self.v * s
    }

    fn distance(self, p: Point) -> f32 {
        let segment = |a: Point, b: Point| {
            let d = b - a;
            let t = (dot(p - a, d) / dot(d, d).max(0.001)).clamp(0.0, 1.0);
            p.distance(a + d * t)
        };
        if self.channel == Channel::Rotation {
            (0..SEGMENTS)
                .map(|i| segment(self.ring(i), self.ring(i + 1)))
                .fold(f32::INFINITY, f32::min)
        } else {
            let label = self.center
                + self.u
                + unit(self.u)
                    * if self.channel == Channel::Scale {
                        18.0
                    } else {
                        15.0
                    };
            segment(self.center + self.u * 0.16, self.center + self.u).min(p.distance(label))
        }
    }

    pub fn command(self, start: Point, end: Point) -> Option<Edit> {
        let pixels = dot(end - start, unit(self.u));
        let axis = self.axis;
        match self.channel {
            Channel::Position => {
                // Invert the perspective divide along the picked axis, not a fixed world step.
                let denominator = self.pixels_per_meter - pixels * self.depth_slope;
                if denominator <= 0.001 {
                    return None;
                }
                Some(Edit::Translate {
                    delta: axis.vector(pixels / denominator),
                })
            }
            Channel::Scale => Some(Edit::ScaleAxis {
                axis,
                factor: (1.0 + pixels / RADIUS).clamp(0.01, 100.0),
            }),
            Channel::Rotation => {
                let angle =
                    |p: Point| cross(self.u, p - self.center).atan2(cross(p - self.center, self.v));
                let delta = angle(end) - angle(start);
                let degrees = delta.sin().atan2(delta.cos()).to_degrees();
                Some(Edit::Rotate {
                    degrees: axis.vector(degrees),
                })
            }
        }
    }

    fn draw(self, frame: &mut Frame, active: bool) {
        let color = if active {
            Color::from_rgb8(255, 196, 54)
        } else {
            match self.axis {
                Axis::X => Color::from_rgb8(243, 66, 74),
                Axis::Y => Color::from_rgb8(22, 184, 100),
                Axis::Z => Color::from_rgb8(46, 129, 255),
            }
        };
        let end = self.center + self.u;
        let shadow = Color::from_rgba(0.04, 0.07, 0.12, 0.62);
        let path = if self.channel == Channel::Rotation {
            Path::new(|p| {
                p.move_to(self.ring(0));
                for i in 1..=SEGMENTS {
                    p.line_to(self.ring(i));
                }
            })
        } else {
            Path::line(self.center, end)
        };
        let width = if active { 4.0 } else { 2.5 };
        frame.stroke(
            &path,
            Stroke::default().with_color(shadow).with_width(width + 2.0),
        );
        frame.stroke(&path, Stroke::default().with_color(color).with_width(width));
        let label = match self.channel {
            Channel::Rotation => {
                let i = [8, 40, 62][self.axis as usize];
                self.ring(i)
            }
            Channel::Position => {
                let d = unit(self.u);
                let side = Vector::new(-d.y, d.x) * 6.0;
                frame.fill(
                    &Path::new(|p| {
                        p.move_to(end + d * 3.0);
                        p.line_to(end - d * 13.0 + side);
                        p.line_to(end - d * 13.0 - side);
                        p.close();
                    }),
                    color,
                );
                end + d * 15.0
            }
            Channel::Scale => {
                frame.fill_rectangle(end - Vector::new(6.0, 6.0), Size::new(12., 12.), color);
                end + unit(self.u) * 18.0
            }
        };
        frame.fill(&Path::circle(label, 9.0), shadow);
        frame.fill(&Path::circle(label, 8.0), color);
        frame.fill_text(Text {
            content: format!("{:?}", self.axis),
            position: label - Vector::new(3.6, 6.4),
            color: Color::WHITE,
            size: iced::Pixels(11.0),
            ..Text::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projected_handle_pick_and_transform_agree_for_both_projections() {
        let image = Rectangle::new(Point::new(170., 70.), Size::new(800., 520.));
        for orthographic in [false, true] {
            let camera = Camera3D {
                orthographic,
                target: [0.; 3],
                yaw_deg: 32.,
                pitch_deg: 22.,
                ..Default::default()
            };
            for channel in [Channel::Position, Channel::Scale, Channel::Rotation] {
                let gizmo = Gizmo {
                    camera,
                    channel,
                    transform: Default::default(),
                };
                assert_eq!(gizmo.handles(image).count(), 3);
                for h in gizmo.handles(image) {
                    let start = h.center + h.u;
                    let end = if channel == Channel::Rotation {
                        h.center + h.v
                    } else {
                        start + h.u * 0.25
                    };
                    let cmd = h.command(start, end).unwrap();
                    if channel != Channel::Rotation {
                        assert_eq!(gizmo.hit(image, start).unwrap().axis, h.axis);
                    }
                    let t = cmd.transformed(gizmo.transform, gizmo.transform).unwrap();
                    match channel {
                        Channel::Rotation => {
                            assert!((t.rotation_deg[h.axis as usize] - 90.).abs() < 0.01)
                        }
                        Channel::Scale => assert!((t.scale[h.axis as usize] - 1.25).abs() < 0.001),
                        Channel::Position => {
                            let moved = Gizmo {
                                transform: t,
                                ..gizmo
                            }
                            .handles(image)
                            .next()
                            .unwrap();
                            assert!(moved.center.distance(h.center + h.u * 0.25) < 0.01);
                        }
                    }
                }
            }
        }
    }
}
