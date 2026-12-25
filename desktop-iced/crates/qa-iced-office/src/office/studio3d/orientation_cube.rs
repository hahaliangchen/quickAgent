//! Interactive 3D Orientation Cube (方向立方体) rendered in the viewport's top-right corner.
//! Tracks the live `Camera3D::view_matrix()` and snaps cleanly to exact orthographic standard views
//! on face click without leaking into `capture_viewport` or `ExportPng`.

use iced::widget::canvas::{self, Path, Stroke, Text};
use iced::{Color, Point, Rectangle};
use qa_3d_core::{Camera3D, StandardView, Vec3};

const CUBE_MARGIN: f32 = 16.0;
const CUBE_RADIUS: f32 = 34.0;
const HALF_EXTENT: f32 = 0.56;

#[derive(Debug, Clone, Copy)]
pub(super) struct OrientationCube {
    pub camera: Camera3D,
}

#[derive(Debug, Clone, Copy)]
struct FaceSpec {
    view: StandardView,
    label: &'static str,
    normal: Vec3,
    corners: [Vec3; 4],
    accent: Color,
}

const FACES: [FaceSpec; 6] = [
    FaceSpec {
        view: StandardView::Front,
        label: "前",
        normal: Vec3::Z,
        corners: [
            Vec3::new(-HALF_EXTENT, -HALF_EXTENT, HALF_EXTENT),
            Vec3::new(HALF_EXTENT, -HALF_EXTENT, HALF_EXTENT),
            Vec3::new(HALF_EXTENT, HALF_EXTENT, HALF_EXTENT),
            Vec3::new(-HALF_EXTENT, HALF_EXTENT, HALF_EXTENT),
        ],
        accent: Color::from_rgb(0.24, 0.52, 0.94),
    },
    FaceSpec {
        view: StandardView::Back,
        label: "后",
        normal: Vec3::NEG_Z,
        corners: [
            Vec3::new(HALF_EXTENT, -HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(-HALF_EXTENT, -HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(-HALF_EXTENT, HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(HALF_EXTENT, HALF_EXTENT, -HALF_EXTENT),
        ],
        accent: Color::from_rgb(0.32, 0.44, 0.68),
    },
    FaceSpec {
        view: StandardView::Right,
        label: "右",
        normal: Vec3::X,
        corners: [
            Vec3::new(HALF_EXTENT, -HALF_EXTENT, HALF_EXTENT),
            Vec3::new(HALF_EXTENT, -HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(HALF_EXTENT, HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(HALF_EXTENT, HALF_EXTENT, HALF_EXTENT),
        ],
        accent: Color::from_rgb(0.88, 0.30, 0.30),
    },
    FaceSpec {
        view: StandardView::Left,
        label: "左",
        normal: Vec3::NEG_X,
        corners: [
            Vec3::new(-HALF_EXTENT, -HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(-HALF_EXTENT, -HALF_EXTENT, HALF_EXTENT),
            Vec3::new(-HALF_EXTENT, HALF_EXTENT, HALF_EXTENT),
            Vec3::new(-HALF_EXTENT, HALF_EXTENT, -HALF_EXTENT),
        ],
        accent: Color::from_rgb(0.68, 0.34, 0.34),
    },
    FaceSpec {
        view: StandardView::Top,
        label: "顶",
        normal: Vec3::Y,
        corners: [
            Vec3::new(-HALF_EXTENT, HALF_EXTENT, HALF_EXTENT),
            Vec3::new(HALF_EXTENT, HALF_EXTENT, HALF_EXTENT),
            Vec3::new(HALF_EXTENT, HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(-HALF_EXTENT, HALF_EXTENT, -HALF_EXTENT),
        ],
        accent: Color::from_rgb(0.18, 0.66, 0.38),
    },
    FaceSpec {
        view: StandardView::Bottom,
        label: "底",
        normal: Vec3::NEG_Y,
        corners: [
            Vec3::new(-HALF_EXTENT, -HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(HALF_EXTENT, -HALF_EXTENT, -HALF_EXTENT),
            Vec3::new(HALF_EXTENT, -HALF_EXTENT, HALF_EXTENT),
            Vec3::new(-HALF_EXTENT, -HALF_EXTENT, HALF_EXTENT),
        ],
        accent: Color::from_rgb(0.28, 0.52, 0.38),
    },
];

struct ProjectedFace {
    spec: FaceSpec,
    pts: [Point; 4],
    center: Point,
    depth: f32,
    facing: f32,
}

impl Default for OrientationCube {
    fn default() -> Self {
        Self {
            camera: Camera3D::default(),
        }
    }
}

impl OrientationCube {
    pub fn new(camera: Camera3D) -> Self {
        Self { camera }
    }

    pub fn center(image: Rectangle) -> Point {
        Point::new(
            image.x + image.width - CUBE_MARGIN - CUBE_RADIUS,
            image.y + image.height - CUBE_MARGIN - CUBE_RADIUS - 34.0,
        )
    }

    pub fn contains_region(image: Rectangle, pt: Point) -> bool {
        if image.width < 180.0 || image.height < 140.0 {
            return false;
        }
        pt.distance(Self::center(image)) <= CUBE_RADIUS + 8.0
    }

    fn project(&self, image: Rectangle) -> Vec<ProjectedFace> {
        let center = Self::center(image);
        let view = self.camera.view_matrix();
        let mut faces = Vec::with_capacity(6);
        for spec in FACES {
            let n_cam = view.transform_vector3(spec.normal);
            // In right-handed view space, camera looks along -Z, so +Z faces the viewer.
            if n_cam.z <= 0.08 {
                continue;
            }
            let mut pts = [Point::ORIGIN; 4];
            let mut depth = 0.0;
            let mut cx = 0.0;
            let mut cy = 0.0;
            for (i, &corner) in spec.corners.iter().enumerate() {
                let c = view.transform_vector3(corner);
                // Mild foreshortening for crisp 3D depth perception
                let persp = 1.0 / (1.0 - c.z * 0.16);
                let px = center.x + c.x * CUBE_RADIUS * 1.05 * persp;
                let py = center.y - c.y * CUBE_RADIUS * 1.05 * persp;
                pts[i] = Point::new(px, py);
                cx += px;
                cy += py;
                depth += c.z;
            }
            faces.push(ProjectedFace {
                spec,
                pts,
                center: Point::new(cx * 0.25, cy * 0.25),
                depth: depth * 0.25,
                facing: n_cam.z.clamp(0.0, 1.0),
            });
        }
        faces.sort_by(|a, b| a.depth.total_cmp(&b.depth));
        faces
    }

    pub fn hit(&self, image: Rectangle, pt: Point) -> Option<StandardView> {
        if !Self::contains_region(image, pt) {
            return None;
        }
        // Check front-most faces first
        for face in self.project(image).into_iter().rev() {
            if point_in_quad(pt, face.pts) {
                return Some(face.spec.view);
            }
        }
        None
    }

    pub fn draw(&self, frame: &mut canvas::Frame, image: Rectangle, hovered: Option<StandardView>) {
        if image.width < 180.0 || image.height < 140.0 {
            return;
        }
        let center = Self::center(image);
        // Subtle circular backdrop plate
        let plate = Path::circle(center, CUBE_RADIUS + 6.0);
        frame.fill(&plate, Color::from_rgba8(15, 23, 42, 0.56));
        frame.stroke(
            &plate,
            Stroke::default()
                .with_color(Color::from_rgba8(255, 255, 255, 0.16))
                .with_width(1.0),
        );

        let faces = self.project(image);
        for face in &faces {
            let is_hover = hovered == Some(face.spec.view);
            let shade = 0.20 + 0.16 * face.facing;
            let fill = if is_hover {
                Color::from_rgba(
                    face.spec.accent.r,
                    face.spec.accent.g,
                    face.spec.accent.b,
                    0.82,
                )
            } else {
                Color::from_rgba(shade, shade + 0.03, shade + 0.08, 0.90)
            };
            let border = if is_hover {
                Color::WHITE
            } else {
                Color::from_rgba(
                    face.spec.accent.r,
                    face.spec.accent.g,
                    face.spec.accent.b,
                    0.78,
                )
            };
            let path = Path::new(|b| {
                b.move_to(face.pts[0]);
                b.line_to(face.pts[1]);
                b.line_to(face.pts[2]);
                b.line_to(face.pts[3]);
                b.close();
            });
            frame.fill(&path, fill);
            frame.stroke(
                &path,
                Stroke::default()
                    .with_color(border)
                    .with_width(if is_hover { 1.8 } else { 1.1 }),
            );
            if face.facing > 0.28 {
                frame.fill_text(Text {
                    content: face.spec.label.to_owned(),
                    position: face.center,
                    color: Color::from_rgba(1.0, 1.0, 1.0, if is_hover { 1.0 } else { 0.92 }),
                    size: iced::Pixels(10.5),
                    font: crate::views::semibold_font(),
                    align_x: iced::alignment::Horizontal::Center.into(),
                    align_y: iced::alignment::Vertical::Center,
                    shaping: iced::widget::text::Shaping::Advanced,
                    ..Text::default()
                });
            }
        }
    }
}

fn point_in_quad(p: Point, q: [Point; 4]) -> bool {
    let mut pos = 0;
    let mut neg = 0;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross > 0.0 {
            pos += 1;
        } else if cross < 0.0 {
            neg += 1;
        }
    }
    pos == 0 || neg == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orientation_cube_hits_exact_standard_views_from_default_and_ortho_cameras() {
        let image = Rectangle::new(Point::ORIGIN, iced::Size::new(960.0, 540.0));
        let mut cam = Camera3D::default();
        for view in [
            StandardView::Front,
            StandardView::Back,
            StandardView::Right,
            StandardView::Left,
            StandardView::Top,
            StandardView::Bottom,
        ] {
            cam.set_standard_view(view, Some(true));
            let cube = OrientationCube::new(cam);
            let center = OrientationCube::center(image);
            assert_eq!(cube.hit(image, center), Some(view), "center click must hit {view:?}");
        }
        // Isometric perspective camera exposes Front, Left (yaw=-36), and Top simultaneously
        let iso = OrientationCube::new(Camera3D::default());
        let faces = iso.project(image);
        assert_eq!(faces.len(), 3);
        for f in faces {
            assert_eq!(iso.hit(image, f.center), Some(f.spec.view));
        }
    }
}
