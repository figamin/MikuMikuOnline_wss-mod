use crate::mesh::ModelData;
use glam::Vec3;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy)]
pub struct TriHit {
    pub positions: [Vec3; 3],
    pub normal: Vec3,
    pub hit_point: Vec3,
    pub t: f32,
}

#[derive(Debug, Clone)]
struct Triangle {
    v: [Vec3; 3],
    normal: Vec3,
    min: Vec3,
    max: Vec3,
}

/// Uniform 3D spatial hash collider replacing DxLib `MV1SetupCollInfo` / `MV1CollCheck_*`.
#[derive(Debug, Clone)]
pub struct StageCollider {
    triangles: Vec<Triangle>,
    cell_size: f32,
    grid: HashMap<(i32, i32, i32), Vec<usize>>,
}

impl StageCollider {
    pub fn build(model: &ModelData, scale: f32) -> Self {
        let mut triangles = Vec::new();
        for chunk in model.indices.chunks_exact(3) {
            let p0 = model.vertices[chunk[0] as usize].pos * scale;
            let p1 = model.vertices[chunk[1] as usize].pos * scale;
            let p2 = model.vertices[chunk[2] as usize].pos * scale;
            let e1 = p1 - p0;
            let e2 = p2 - p0;
            let cross = e1.cross(e2);
            let len_sq = cross.length_squared();
            if len_sq < 1e-8 {
                continue;
            }
            let normal = cross / len_sq.sqrt();
            let min = p0.min(p1).min(p2);
            let max = p0.max(p1).max(p2);
            triangles.push(Triangle {
                v: [p0, p1, p2],
                normal,
                min,
                max,
            });
        }

        let cell_size = (2.0 * scale).max(4.0);
        let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
        for (ti, tri) in triangles.iter().enumerate() {
            let cmin = cell_coord(tri.min, cell_size);
            let cmax = cell_coord(tri.max, cell_size);
            // Guard against huge single triangles blowing up memory
            let span_x = (cmax.0 - cmin.0).min(32);
            let span_y = (cmax.1 - cmin.1).min(32);
            let span_z = (cmax.2 - cmin.2).min(32);
            for cx in cmin.0..=cmin.0 + span_x {
                for cy in cmin.1..=cmin.1 + span_y {
                    for cz in cmin.2..=cmin.2 + span_z {
                        grid.entry((cx, cy, cz)).or_default().push(ti);
                    }
                }
            }
        }

        Self {
            triangles,
            cell_size,
            grid,
        }
    }

    fn candidate_triangles(&self, min_p: Vec3, max_p: Vec3) -> Vec<usize> {
        let cmin = cell_coord(min_p, self.cell_size);
        let cmax = cell_coord(max_p, self.cell_size);
        let mut out = Vec::new();
        for cx in cmin.0..=cmax.0 {
            for cy in cmin.1..=cmax.1 {
                for cz in cmin.2..=cmax.2 {
                    if let Some(list) = self.grid.get(&(cx, cy, cz)) {
                        out.extend_from_slice(list);
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Segment vs mesh intersection returning closest hit along `p1 -> p2`.
    pub fn raycast_segment(&self, p1: Vec3, p2: Vec3) -> Option<TriHit> {
        let min_p = p1.min(p2) - Vec3::splat(0.1);
        let max_p = p1.max(p2) + Vec3::splat(0.1);
        let dir = p2 - p1;
        let seg_len = dir.length();
        if seg_len < 1e-6 {
            return None;
        }
        let dir_n = dir / seg_len;

        let mut best: Option<TriHit> = None;
        for ti in self.candidate_triangles(min_p, max_p) {
            let tri = &self.triangles[ti];
            if let Some(t) = ray_triangle(p1, dir_n, seg_len, &tri.v) {
                if best.as_ref().is_none_or(|b| t < b.t) {
                    best = Some(TriHit {
                        positions: tri.v,
                        normal: tri.normal,
                        hit_point: p1 + dir_n * t,
                        t,
                    });
                }
            }
        }
        best
    }

    /// Capsule vs mesh query returning all intersecting triangles.
    pub fn capsule_query(&self, p1: Vec3, p2: Vec3, radius: f32) -> Vec<TriHit> {
        let pad = Vec3::splat(radius + 0.2);
        let min_p = p1.min(p2) - pad;
        let max_p = p1.max(p2) + pad;
        let r2 = radius * radius;
        let mut hits = Vec::new();

        for ti in self.candidate_triangles(min_p, max_p) {
            let tri = &self.triangles[ti];
            if let Some(pt) = segment_triangle_closest(p1, p2, &tri.v, r2) {
                hits.push(TriHit {
                    positions: tri.v,
                    normal: tri.normal,
                    hit_point: pt,
                    t: 0.0,
                });
            }
        }
        hits
    }

    pub fn get_floor_y(&self, v1: Vec3, v2: Vec3) -> Option<f32> {
        self.raycast_segment(v1, v2).map(|h| h.hit_point.y)
    }

    pub fn floor_exists(
        &self,
        foot_pos: Vec3,
        model_height: f32,
        collision_depth_limit: f32,
        map_scale: f32,
    ) -> Option<Vec3> {
        let p1 = foot_pos + Vec3::new(0.0, 0.5 * model_height * map_scale, 0.0);
        let p2 = foot_pos - Vec3::new(0.0, collision_depth_limit * map_scale, 0.0);
        self.raycast_segment(p1, p2).map(|h| h.hit_point)
    }

    /// Front obstacle detection with wall sliding matching `Stage::FrontCollides`.
    pub fn front_collides(
        &self,
        collision_length: f32,
        current_pos: Vec3,
        prev_pos: Vec3,
        height_begin: f32,
        height_end: f32,
        map_scale: f32,
    ) -> (bool, Vec3) {
        let mut direction = current_pos - prev_pos;
        direction.y = 0.0;
        let dir_len = direction.length();
        if dir_len < 1e-6 {
            return (false, prev_pos);
        }
        let coll_vec = (direction / dir_len) * (collision_length * map_scale);
        let radius = coll_vec.length();
        let tmp_pos = prev_pos + Vec3::new(0.0, height_begin, 0.0);

        let hits = self.capsule_query(
            tmp_pos + coll_vec,
            prev_pos + coll_vec + Vec3::new(0.0, height_end, 0.0),
            radius,
        );
        if hits.is_empty() {
            return (false, prev_pos);
        }

        let mut now_pos = prev_pos;
        for hit in &hits {
            if hit.positions[0].y < tmp_pos.y
                && hit.positions[1].y < tmp_pos.y
                && hit.positions[2].y < tmp_pos.y
            {
                continue;
            }
            let delta = current_pos - prev_pos;
            let slide_vec = hit.normal.cross(delta.cross(hit.normal));
            now_pos += slide_vec;

            let slide_hits = self.capsule_query(
                now_pos + Vec3::new(0.0, height_begin, 0.0),
                now_pos + Vec3::new(0.0, height_end, 0.0),
                radius,
            );
            if !slide_hits.is_empty() {
                let mut pushed = false;
                for sh in &slide_hits {
                    let denom = sh.normal.length() * delta.length();
                    if denom > 1e-6 {
                        let angle = (sh.normal.dot(delta) / denom)
                            .clamp(-1.0, 1.0)
                            .acos()
                            .to_degrees();
                        if angle < 90.0 || angle > 270.0 {
                            now_pos += sh.normal * (0.1 * map_scale);
                            pushed = true;
                            break;
                        }
                    }
                }
                if !pushed {
                    now_pos = prev_pos;
                }
            }
            return (true, now_pos);
        }

        (false, prev_pos)
    }
}

fn cell_coord(p: Vec3, cell: f32) -> (i32, i32, i32) {
    (
        (p.x / cell).floor() as i32,
        (p.y / cell).floor() as i32,
        (p.z / cell).floor() as i32,
    )
}

/// Möller–Trumbore ray-triangle intersection returning distance `t` in `[0, max_t]`.
fn ray_triangle(orig: Vec3, dir: Vec3, max_t: f32, v: &[Vec3; 3]) -> Option<f32> {
    let e1 = v[1] - v[0];
    let e2 = v[2] - v[0];
    let h = dir.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-6 {
        return None;
    }
    let f = 1.0 / a;
    let s = orig - v[0];
    let u = f * s.dot(h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let vv = f * dir.dot(q);
    if vv < 0.0 || u + vv > 1.0 {
        return None;
    }
    let t = f * e2.dot(q);
    if t >= 0.0 && t <= max_t {
        Some(t)
    } else {
        None
    }
}

fn closest_point_on_triangle(p: Vec3, v: &[Vec3; 3]) -> Vec3 {
    let a = v[0];
    let b = v[1];
    let c = v[2];
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;

    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }

    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }

    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

fn segment_triangle_closest(p1: Vec3, p2: Vec3, tri: &[Vec3; 3], r2: f32) -> Option<Vec3> {
    // Sample segment endpoints + midpoint + projection onto triangle plane for fast, reliable hits.
    for t in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
        let sp = p1.lerp(p2, t);
        let cp = closest_point_on_triangle(sp, tri);
        if sp.distance_squared(cp) <= r2 {
            return Some(cp);
        }
    }
    // Check triangle vertices against segment
    let seg = p2 - p1;
    let seg_len_sq = seg.length_squared().max(1e-6);
    for &tv in tri {
        let u = ((tv - p1).dot(seg) / seg_len_sq).clamp(0.0, 1.0);
        let sp = p1 + seg * u;
        if sp.distance_squared(tv) <= r2 {
            return Some(tv);
        }
    }
    None
}
