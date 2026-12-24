//! Project the source cage once per draw/pick; don't infer element IDs from
//! triangles produced by modifiers. Points/edges and marquee use X-ray selection.
use iced::widget::canvas::{Frame, Path, Stroke};
use iced::{Color, Point, Rectangle};
use qa_3d_core::{Camera3D, Edit, Element, MeshSelection, Transform3D};

pub(super) struct Cage {
    pub mesh: MeshSelection,
    pub camera: Camera3D,
    pub model: Transform3D,
    pub drag: Option<[f32; 3]>,
}
#[derive(Clone, Copy)]
struct Screen {
    p: Point,
    depth: f32,
}
fn cross(p: iced::Vector, q: iced::Vector) -> f32 {
    p.x * q.y - p.y * q.x
}
fn dot(p: iced::Vector, q: iced::Vector) -> f32 {
    p.x * q.x + p.y * q.y
}
impl Cage {
    fn project(&self, image: Rectangle) -> Vec<Option<Screen>> {
        let projection = self.camera.view_proj(image.width / image.height.max(1.));
        let model = self.model.matrix();
        let selected = self.drag.map(|d| (d, self.mesh.vertices()));
        self.mesh
            .topology
            .positions
            .iter()
            .enumerate()
            .map(|(i, &local)| {
                let mut world = model.transform_point3(local);
                if let Some((delta, ids)) = &selected
                    && ids.contains(&i)
                {
                    world.x += delta[0];
                    world.y += delta[1];
                    world.z += delta[2];
                }
                let c = projection * world.extend(1.);
                if c.w <= 0. || c.z < 0. || c.z > c.w {
                    return None;
                }
                let p = Point::new(
                    image.x + image.width * 0.5 * (1. + c.x / c.w),
                    image.y + image.height * 0.5 * (1. - c.y / c.w),
                );
                Some(Screen {
                    p,
                    depth: c.z / c.w,
                })
            })
            .collect()
    }
    pub fn pick(&self, image: Rectangle, point: Point, extend: bool) -> Edit {
        let points = self.project(image);
        let t = &self.mesh.topology;
        let hit = |id: usize| -> Option<(f32, f32, usize)> {
            let (dist, z) = match self.mesh.mode {
                Element::Vertex => {
                    let a = points[id]?;
                    (point.distance(a.p), a.depth)
                }
                Element::Edge => {
                    let [i, j] = t.edges[id];
                    let (a, b) = (points[i]?, points[j]?);
                    let v = b.p - a.p;
                    let f = (dot(point - a.p, v) / dot(v, v).max(1e-8)).clamp(0., 1.);
                    (
                        point.distance(a.p + v * f),
                        a.depth + (b.depth - a.depth) * f,
                    )
                }
                Element::Face => {
                    let [i, j, k] = t.faces[id];
                    let (a, b, c) = (points[i]?, points[j]?, points[k]?);
                    let area = cross(b.p - a.p, c.p - a.p);
                    if area.abs() < 1e-6 {
                        return None;
                    }
                    let u = cross(point - a.p, c.p - a.p) / area;
                    let v = cross(b.p - a.p, point - a.p) / area;
                    if u < -1e-5 || v < -1e-5 || u + v > 1.00001 {
                        return None;
                    }
                    (
                        0.,
                        a.depth + u * (b.depth - a.depth) + v * (c.depth - a.depth),
                    )
                }
            };
            let id = if self.mesh.mode == Element::Face {
                t.owner(id)
            } else {
                id
            };
            (dist <= 8.).then_some((dist, z, id))
        };
        let count = if self.mesh.mode == Element::Face {
            t.faces.len()
        } else {
            t.count(self.mesh.mode)
        };
        let best = (0..count)
            .filter_map(hit)
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        Edit::SelectElements {
            ids: best.map(|x| x.2).into_iter().collect(),
            extend,
        }
    }
    pub fn marquee(&self, image: Rectangle, start: Point, end: Point, extend: bool) -> Edit {
        let points = self.project(image);
        let t = &self.mesh.topology;
        let inside = |id: usize| -> Option<usize> {
            let ids: &[usize] = match self.mesh.mode {
                Element::Vertex => std::slice::from_ref(&id),
                Element::Edge => &t.edges[id],
                Element::Face => t.face(id),
            };
            let mut p = Point::ORIGIN;
            for &v in ids {
                p = p + (points[v]?.p - Point::ORIGIN) * (1. / ids.len() as f32);
            }
            (image.contains(p)
                && (start.x.min(end.x)..=start.x.max(end.x)).contains(&p.x)
                && (start.y.min(end.y)..=start.y.max(end.y)).contains(&p.y))
            .then_some(id)
        };
        let ids = (0..t.count(self.mesh.mode))
            .filter_map(inside)
            .filter(|id| !extend || !self.mesh.ids.contains(id))
            .collect();
        Edit::SelectElements { ids, extend }
    }
    pub fn draw(&self, frame: &mut Frame, image: Rectangle) {
        let points = self.project(image);
        let t = &self.mesh.topology;
        let m = &self.mesh;
        let accent = Color::from_rgb8(255, 166, 40);
        if m.mode == Element::Face {
            let patch = Path::new(|b| {
                for (id, triangle) in t.faces.iter().enumerate() {
                    if !m.ids.contains(&t.owner(id)) {
                        continue;
                    }
                    if let [Some(a), Some(c), Some(d)] = triangle.map(|i| points[i]) {
                        b.move_to(a.p);
                        b.line_to(c.p);
                        b.line_to(d.p);
                        b.close();
                    }
                }
            });
            frame.fill(&patch, Color::from_rgba8(255, 166, 40, 0.5));
        }
        let wire = Path::new(|b| {
            for &[i, j] in &t.edges {
                if let (Some(a), Some(c)) = (points[i], points[j]) {
                    b.move_to(a.p);
                    b.line_to(c.p);
                }
            }
        });
        frame.stroke(
            &wire,
            Stroke::default()
                .with_width(1.)
                .with_color(Color::from_rgba8(35, 78, 112, 0.58)),
        );
        if m.mode == Element::Vertex {
            for active in [false, true] {
                let dots = Path::new(|b| {
                    for (id, pt) in points.iter().enumerate() {
                        if let Some(s) = pt
                            && m.ids.contains(&id) == active
                        {
                            let r = if active {
                                4.5
                            } else if points.len() > 4000 {
                                1.5
                            } else {
                                3.
                            };
                            b.rectangle(
                                Point::new(s.p.x - r, s.p.y - r),
                                iced::Size::new(2. * r, 2. * r),
                            );
                        }
                    }
                });
                frame.fill(
                    &dots,
                    if active {
                        accent
                    } else {
                        Color::from_rgb8(54, 174, 244)
                    },
                );
            }
        } else {
            let edges = Path::new(|b| {
                for &id in &m.ids {
                    let mut line = |[i, j]: [usize; 2]| {
                        if let (Some(a), Some(c)) = (points[i], points[j]) {
                            b.move_to(a.p);
                            b.line_to(c.p);
                        }
                    };
                    if m.mode == Element::Edge {
                        line(t.edges[id]);
                    } else {
                        let face = t.face(id);
                        for (&a, &b) in face.iter().zip(face.iter().cycle().skip(1)) {
                            line([a, b]);
                        }
                    }
                }
            });
            frame.stroke(&edges, Stroke::default().with_color(accent).with_width(2.5));
        }
    }
}
