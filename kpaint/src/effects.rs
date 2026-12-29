//! Effects: every pixel is made from many others, or from nothing.

use crate::area::{rows, Area};
use crate::blend::{dry, from_hsv, join, lay, light, mix, scale, split, wet, Blend};
use crate::blur::{boxed, soften, soften_colours};
use crate::effect::{between, byte, chance, drift, ease, narrow, slide, tint, wide, with_colours, Edge, Effect, Group, Group::*, Job, Knob, Start, Wide, EDGES};
use std::f32::consts::{PI, TAU};

const fn effect(group: Group, name: &'static str, glyph: &'static str, around: i32, knobs: &'static [Knob], run: fn(&Job) -> Vec<u32>) -> Effect {
    Effect { name, group, glyph, knobs, around, run }
}

const fn choice(name: &'static str, of: &'static [&'static str], start: usize) -> Knob {
    Knob::Choice { name, of, start }
}

const fn switch(name: &'static str, start: bool) -> Knob {
    Knob::Switch { name, start }
}

const fn colour(name: &'static str, start: Start) -> Knob {
    Knob::Colour { name, start }
}

const MIDDLE: Knob = Knob::Spot { name: "Middle" };

pub const ALL: &[Effect] = &[
    // ---- blur ----
    effect(Blur, "Gaussian blur", "\u{E727}", 600, &[slide("Radius", 0.0, 200.0, 4.0, " px")], |job| {
        let all = job.blurred(job.n(0) / 2.0);
        job.from_field(&all, |_, _, p| narrow(p))
    }),
    effect(Blur, "Box blur", "\u{E739}", 200, &[slide("Width", 0.0, 200.0, 8.0, " px"), slide("Height", 0.0, 200.0, 8.0, " px")], |job| {
        let mut all = job.wides();
        boxed(&mut all, job.w, job.n(0) as usize, job.n(1) as usize);
        job.from_field(&all, |_, _, p| narrow(p))
    }),
    effect(Blur, "Motion blur", "\u{E72A}", 200, &[Knob::Angle { name: "Direction", start: 25.0 }, slide("Distance", 1.0, 200.0, 20.0, " px"), switch("To both sides", true)], |job| {
        let ((sin, cos), long) = (job.n(0).to_radians().sin_cos(), job.n(1));
        let start = if job.on(2) { -long / 2.0 } else { 0.0 };
        let count = long.ceil() as usize + 1;
        average(job, move |x, y| (count, move |i| {
            let t = start + long * i as f32 / (count - 1).max(1) as f32;
            (x + cos * t, y - sin * t)
        }))
    }),
    effect(Blur, "Zoom blur", "\u{E8A3}", 0, &[slide("Strength", 0.0, 100.0, 20.0, " %"), MIDDLE], |job| {
        let (much, middle) = (job.n(0) / 100.0 * 0.6, job.spot(1));
        average(job, move |x, y| {
            let (dx, dy) = (x - middle.0, y - middle.1);
            let count = ((dx.hypot(dy) * much / 1.5) as usize).clamp(1, 80);
            (count, move |i| {
                let t = 1.0 - much * i as f32 / count as f32;
                (middle.0 + dx * t, middle.1 + dy * t)
            })
        })
    }),
    effect(Blur, "Radial blur", "\u{E7AD}", 0, &[slide("Turn", 0.0, 90.0, 6.0, "°"), MIDDLE], |job| {
        let (turn, middle) = (job.n(0).to_radians(), job.spot(1));
        average(job, move |x, y| {
            let (dx, dy) = (x - middle.0, y - middle.1);
            let count = ((dx.hypot(dy) * turn / 1.5) as usize).clamp(1, 120);
            (count, move |i| {
                let (sin, cos) = (turn * (i as f32 / count as f32 - 0.5)).sin_cos();
                (middle.0 + dx * cos - dy * sin, middle.1 + dx * sin + dy * cos)
            })
        })
    }),
    effect(Blur, "Lens blur", "\u{E722}", 100, &[slide("Radius", 1.0, 100.0, 10.0, " px"), slide("Bright spots", 0.0, 100.0, 40.0, " %")], lens),
    effect(Blur, "Surface blur", "\u{E8D3}", 40, &[slide("Radius", 1.0, 40.0, 8.0, " px"), slide("Threshold", 1.0, 100.0, 18.0, "")], |job| surface(job, job.n(0), job.n(1))),
    effect(Blur, "Median", "\u{E9E9}", 60, &[slide("Radius", 1.0, 60.0, 5.0, " px"), slide("Percentile", 0.0, 100.0, 50.0, " %")], median),
    effect(Blur, "Fragment", "\u{E8C6}", 100, &[slide("Copies", 2.0, 12.0, 4.0, ""), slide("Distance", 1.0, 100.0, 10.0, " px"), Knob::Angle { name: "Turn", start: 0.0 }], |job| {
        let (count, far, turn) = (job.n(0) as usize, job.n(1), job.n(2).to_radians());
        average(job, move |x, y| (count, move |i| {
            let (sin, cos) = (turn + TAU * i as f32 / count as f32).sin_cos();
            (x + cos * far, y - sin * far)
        }))
    }),
    effect(Blur, "Tilt shift", "\u{E89A}", 0, &[slide("Blur", 1.0, 60.0, 14.0, " px"), slide("Sharp part", 2.0, 90.0, 20.0, " %"), Knob::Angle { name: "Turn", start: 0.0 }, MIDDLE], tilt),
    // ---- sharpen and noise ----
    effect(Sharpen, "Sharpen", "\u{E9F5}", 80, &[slide("Strength", 0.0, 300.0, 80.0, " %"), slide("Radius", 0.3, 20.0, 1.5, " px"), slide("Threshold", 0.0, 60.0, 0.0, "")], |job| unsharp(job, job.n(0) / 100.0, job.n(1), job.n(2))),
    effect(Sharpen, "Details", "\u{E8B3}", 300, &[slide("Strength", 0.0, 100.0, 35.0, " %")], |job| unsharp(job, job.n(0) / 100.0, (job.half() / 12.0).clamp(8.0, 90.0), 0.0)),
    effect(Sharpen, "Add noise", "\u{E9F5}", 0, &[slide("Strength", 0.0, 100.0, 25.0, " %"), slide("Color", 0.0, 100.0, 100.0, " %"), slide("Amount", 1.0, 100.0, 100.0, " %"), Knob::Seed], |job| {
        let [much, coloured, share] = [0, 1, 2].map(|at| job.n(at) / 100.0);
        let seed = job.n(3) as u32 * 16;
        with_place(job, |x, y, p| {
            if chance(x, y, seed + 5) > share {
                return p;
            }
            let one = |at: u32| (chance(x, y, seed + at) + chance(x, y, seed + at + 7) - 1.0) * 255.0 * much;
            let grey = one(0);
            let [b, g, r, _] = split(p).map(|c| c as f32);
            with_colours(p, [b + between(grey, one(1), coloured), g + between(grey, one(2), coloured), r + between(grey, one(3), coloured)])
        })
    }),
    effect(Sharpen, "Film grain", "\u{E714}", 0, &[slide("Strength", 0.0, 100.0, 30.0, " %"), slide("Size", 1.0, 8.0, 1.6, " px"), Knob::Seed], |job| {
        let (much, size, seed) = (job.n(0) * 1.6, job.n(1), job.n(2) as u32);
        with_place(job, |x, y, p| {
            let grain = drift(x as f32 / size + 0.3, y as f32 / size + 0.7, seed) - 0.5;
            let much = much * (1.1 - (light(p) / 255.0 - 0.45).abs() * 1.4);
            with_colours(p, colours(p).map(|c| c + grain * much))
        })
    }),
    effect(Sharpen, "Reduce noise", "\u{E767}", 12, &[slide("Strength", 1.0, 100.0, 30.0, " %")], |job| surface(job, 1.0 + job.n(0) / 100.0 * 6.0, 4.0 + job.n(0) * 0.4)),
    // ---- distort ----
    effect(Distort, "Bulge", "\u{E7AD}", 0, &[slide("Strength", -100.0, 100.0, 45.0, ""), slide("Size", 10.0, 200.0, 100.0, " %"), MIDDLE], |job| {
        let (much, reach, (cx, cy)) = (job.n(0) / 100.0, job.half() * job.n(1) / 100.0, job.spot(2));
        job.warp(Edge::Last, move |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let t = dx.hypot(dy) / reach;
            if t >= 1.0 || t < 1e-4 {
                return (x, y);
            }
            let by = if much > 0.0 { t.powf(much * 1.5) } else { 1.0 - much * (1.0 - t).powi(2) * 1.5 };
            (cx + dx * by, cy + dy * by)
        })
    }),
    effect(Distort, "Twist", "\u{E7AD}", 0, &[slide("Turn", -720.0, 720.0, 120.0, "°"), slide("Size", 10.0, 200.0, 100.0, " %"), MIDDLE], |job| {
        let (turn, reach, (cx, cy)) = (job.n(0).to_radians(), job.half() * job.n(1) / 100.0, job.spot(2));
        job.warp(Edge::Last, move |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let far = 1.0 - (dx.hypot(dy) / reach).min(1.0);
            let (sin, cos) = (turn * far * far).sin_cos();
            (cx + dx * cos - dy * sin, cy + dx * sin + dy * cos)
        })
    }),
    effect(Distort, "Waves", "\u{E9D9}", 0, &[slide("Height", 0.0, 200.0, 12.0, " px"), slide("Length", 4.0, 600.0, 90.0, " px"), slide("Start", 0.0, 360.0, 0.0, "°"), choice("Direction", &["Both", "Up and down", "Left and right"], 0), EDGES], |job| {
        let (high, long, start, way) = (job.n(0), TAU / job.n(1), job.n(2).to_radians(), job.n(3) as u8);
        job.warp(job.edge(4), move |x, y| {
            let one = |t: f32| (t * long + start).sin() * high;
            (if way != 1 { x + one(y) } else { x }, if way != 2 { y + one(x) } else { y })
        })
    }),
    effect(Distort, "Water drop", "\u{EB42}", 0, &[slide("Height", 0.0, 100.0, 14.0, " px"), slide("Length", 4.0, 300.0, 45.0, " px"), slide("Size", 10.0, 200.0, 100.0, " %"), MIDDLE], |job| {
        let (high, long, reach, (cx, cy)) = (job.n(0), TAU / job.n(1), job.half() * job.n(2) / 100.0, job.spot(3));
        job.warp(Edge::Last, move |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let far = dx.hypot(dy).max(0.01);
            let by = (far * long).sin() * high * (1.0 - far / reach).max(0.0) / far;
            (x + dx * by, y + dy * by)
        })
    }),
    effect(Distort, "Dents", "\u{E9F9}", 0, &[slide("Strength", 0.0, 200.0, 25.0, " px"), slide("Size", 4.0, 400.0, 60.0, " px"), slide("Roughness", 1.0, 6.0, 2.0, ""), Knob::Seed, EDGES], |job| {
        let (much, size, fine, seed) = (job.n(0) * 2.0, job.n(1), job.n(2) as u32, job.n(3) as u32);
        job.warp(job.edge(4), move |x, y| (x + (clouds(x / size, y / size, fine, 0.5, seed) - 0.5) * much, y + (clouds(x / size, y / size, fine, 0.5, seed + 99) - 0.5) * much))
    }),
    effect(Distort, "Frosted glass", "\u{E9CE}", 0, &[slide("Distance", 0.0, 100.0, 6.0, " px"), switch("Smooth", true), Knob::Seed], |job| {
        let (far, smooth, seed) = (job.n(0), job.on(1), job.n(2) as u32 * 64);
        average(job, move |x, y| (if smooth { 8 } else { 1 }, move |i| {
            let (turn, long) = (chance(x as i32, y as i32, seed + i as u32) * TAU, chance(x as i32, y as i32, seed + 32 + i as u32).sqrt() * far);
            (x + turn.cos() * long, y + turn.sin() * long)
        }))
    }),
    effect(Distort, "Pixelate", "\u{E80A}", 200, &[slide("Size", 2.0, 200.0, 12.0, " px")], |job| {
        let size = job.n(0) as i32;
        let cells = cells(job, size);
        job.every(|x, y| cells.1[((y - job.own.y0) / size) as usize * cells.0 + ((x - job.own.x0) / size) as usize])
    }),
    effect(Distort, "Crystals", "\u{E9CA}", 0, &[slide("Size", 4.0, 200.0, 24.0, " px"), slide("Lines", 0.0, 100.0, 0.0, " %"), Knob::Seed], crystals),
    effect(Distort, "Kaleidoscope", "\u{F158}", 0, &[slide("Parts", 2.0, 24.0, 6.0, ""), Knob::Angle { name: "Turn", start: 0.0 }, slide("Zoom", 0.2, 4.0, 1.0, "×"), MIDDLE], |job| {
        let (part, turn, zoom, (cx, cy)) = (PI / job.n(0).round(), job.n(1).to_radians(), job.n(2), job.spot(3));
        let (mx, my) = ((job.own.x0 + job.own.x1) as f32 / 2.0, (job.own.y0 + job.own.y1) as f32 / 2.0);
        job.warp(Edge::Mirror, move |x, y| {
            let (dx, dy) = (x - mx, y - my);
            let at = (dy.atan2(dx) + turn).rem_euclid(part * 2.0);
            let (sin, cos) = (at.min(part * 2.0 - at) - turn).sin_cos();
            let far = dx.hypot(dy) / zoom;
            (cx + cos * far, cy + sin * far)
        })
    }),
    effect(Distort, "Tiles", "\u{E80A}", 0, &[slide("Size", 8.0, 400.0, 60.0, " px"), slide("Bend", -100.0, 100.0, 35.0, ""), Knob::Angle { name: "Turn", start: 30.0 }], |job| {
        let (size, bend, (sin, cos)) = (job.n(0), job.n(1) / 100.0, job.n(2).to_radians().sin_cos());
        job.warp(Edge::Mirror, move |x, y| {
            let (u, v) = (x * cos - y * sin, x * sin + y * cos);
            let one = |t: f32| t + (t / size * PI).tan().clamp(-4.0, 4.0) * bend * size * 0.25;
            let (u, v) = (one(u), one(v));
            (u * cos + v * sin, v * cos - u * sin)
        })
    }),
    effect(Distort, "Turn and zoom", "\u{E7AD}", 0, &[Knob::Angle { name: "Turn", start: 0.0 }, slide("Zoom", 0.1, 8.0, 1.0, "×"), MIDDLE, EDGES], |job| {
        let ((sin, cos), zoom, (px, py)) = (job.n(0).to_radians().sin_cos(), job.n(1), job.spot(2));
        let (mx, my) = ((job.own.x0 + job.own.x1) as f32 / 2.0, (job.own.y0 + job.own.y1) as f32 / 2.0);
        job.warp(job.edge(4), move |x, y| {
            let (dx, dy) = ((x - px) / zoom, (y - py) / zoom);
            (mx + dx * cos - dy * sin, my + dx * sin + dy * cos)
        })
    }),
    effect(Distort, "Polar", "\u{EA3A}", 0, &[choice("Way", &["Into a circle", "Inside out", "Out of a circle"], 0), slide("Strength", 0.0, 100.0, 100.0, " %")], |job| {
        let (way, much) = (job.n(0) as u8, job.n(1) / 100.0);
        let own = job.own;
        let (left, top, w, h) = (own.x0 as f32, own.y0 as f32, own.w() as f32, own.h() as f32);
        let (cx, cy, reach) = (left + w / 2.0, top + h / 2.0, w.min(h) / 2.0);
        job.warp(Edge::Mirror, move |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let far = dx.hypot(dy).max(0.01);
            let (sx, sy) = match way {
                0 => (left + (dx.atan2(-dy) / TAU + 0.5) * w, top + h - (far / reach).min(1.0) * h),
                1 => (cx + dx / far * reach * reach / far * 0.5, cy + dy / far * reach * reach / far * 0.5),
                _ => {
                    let (sin, cos) = ((x - left) / w * TAU).sin_cos();
                    let far = (1.0 - (y - top) / h) * reach;
                    (cx - sin * far, cy + cos * far)
                }
            };
            (between(x, sx, much), between(y, sy, much))
        })
    }),
    effect(Distort, "Glitch", "\u{E7F4}", 0, &[slide("Strength", 0.0, 100.0, 35.0, " %"), slide("Bands", 2.0, 100.0, 24.0, ""), slide("Color shift", 0.0, 60.0, 6.0, " px"), slide("Lines", 0.0, 100.0, 20.0, " %"), Knob::Seed], glitch),
    // ---- artistic ----
    effect(Art, "Oil painting", "\u{E790}", 12, &[slide("Brush", 1.0, 12.0, 4.0, " px"), slide("Detail", 3.0, 60.0, 24.0, "")], oil),
    effect(Art, "Ink sketch", "\u{EDC6}", 12, &[slide("Lines", 0.0, 100.0, 60.0, " %"), slide("Colors", 0.0, 100.0, 50.0, " %")], |job| {
        let (much, coloured) = (job.n(0) / 100.0, job.n(1) / 100.0);
        let edges = differences(job, 1.0, 2.4);
        job.from_field(&edges, |x, y, edge| {
            let p = job.at(x, y);
            let ink = 1.0 - ease(0.6, 7.0 - much * 5.0, -edge) * (much * 2.5).min(1.0);
            let flat = with_colours(p, colours(p).map(|c| (c / 32.0).round() * 32.0));
            with_colours(p, colours(tint(with_colours(p, [255.0; 3]), flat, coloured)).map(|c| c * ink))
        })
    }),
    effect(Art, "Pencil sketch", "\u{E70F}", 60, &[slide("Tip", 1.0, 30.0, 4.0, " px"), slide("Strength", 0.0, 100.0, 50.0, " %"), switch("In color", false)], |job| {
        let (much, coloured) = (0.6 + job.n(1) / 40.0, job.on(2));
        let mut soft = job.field(|p| 255.0 - light(p));
        soften(&mut soft, job.w, job.n(0));
        job.from_field(&soft, |x, y, soft| {
            let p = job.at(x, y);
            let paper = (light(p) / (256.0 - soft).max(1.0)).min(1.0).powf(much) * 255.0;
            if coloured {
                let y = light(p).max(1.0);
                with_colours(p, colours(p).map(|c| paper * between(1.0, c / y, 0.6)))
            } else {
                with_colours(p, [paper; 3])
            }
        })
    }),
    effect(Art, "Comic", "\u{E8F2}", 40, &[slide("Smoothness", 1.0, 20.0, 6.0, " px"), slide("Colors", 3.0, 16.0, 6.0, ""), slide("Lines", 0.0, 100.0, 60.0, " %")], |job| {
        let smooth = surface(job, job.n(0), 30.0);
        let edges = differences(job, 1.3, 2.6);
        let (steps, much, own) = (job.n(1).round(), job.n(2) / 100.0, job.own);
        job.from_field(&edges, |x, y, edge| {
            let p = smooth[(y - own.y0) as usize * own.w() + (x - own.x0) as usize];
            let old = light(p).max(1.0);
            let new = (old / 255.0 * steps).round() / steps * 255.0;
            let line = 1.0 - ease(1.0, 5.0, -edge) * much;
            with_colours(p, colours(p).map(|c| (new + (c - old) * 1.25) * line))
        })
    }),
    effect(Art, "Halftone", "\u{E9E9}", 80, &[slide("Size", 3.0, 80.0, 8.0, " px"), Knob::Angle { name: "Turn", start: 45.0 }, choice("Kind", &["Black dots", "Printed colors", "Lines", "Own colors"], 0)], halftone),
    effect(Art, "Dither", "\u{E80A}", 0, &[slide("Colors", 2.0, 64.0, 8.0, ""), slide("Pixel size", 1.0, 16.0, 1.0, " px"), choice("Pattern", &["Spread", "Grid", "None"], 0)], dither),
    effect(Art, "Edges", "\u{F158}", 40, &[slide("Width", 0.5, 12.0, 1.0, " px"), slide("Strength", 0.0, 100.0, 50.0, " %"), choice("Look", &["Bright on black", "Dark on white", "Only the edges"], 0)], edges),
    effect(Art, "Emboss", "\u{F5B0}", 40, &[Knob::Angle { name: "Light", start: 135.0 }, slide("Depth", 0.0, 100.0, 40.0, " %"), slide("Width", 0.5, 12.0, 1.0, " px"), slide("Colors", 0.0, 100.0, 0.0, " %")], |job| {
        let ((sin, cos), depth, reach, coloured) = (job.n(0).to_radians().sin_cos(), job.n(1) / 20.0, job.n(2), job.n(3) / 100.0);
        with_place(job, |x, y, p| {
            let at = |by: f32| light(job.sample(x as f32 + 0.5 + cos * by, y as f32 + 0.5 - sin * by, Edge::Last));
            let slope = (at(-reach) - at(reach)) * depth / 2.0;
            with_colours(p, colours(p).map(|c| between(128.0, c, coloured) + slope))
        })
    }),
    effect(Art, "Neon", "\u{E945}", 60, &[slide("Width", 0.5, 8.0, 1.6, " px"), slide("Glow", 0.0, 60.0, 16.0, " px"), slide("Strength", 0.0, 100.0, 60.0, " %")], |job| {
        let much = job.n(2) / 30.0;
        let lines = slopes(job, job.n(0));
        let mut all: Vec<Wide> = lines.iter().map(|(slope, p)| wide(*p).map(|c| c * (slope / 90.0 * much).min(1.6))).collect();
        let sharp = all.clone();
        soften_colours(&mut all, job.w, job.n(1) / 2.0);
        job.from_field(&all, |x, y, glow| {
            let p = sharp[y as usize * job.w + x as usize];
            with_colours(job.at(x, y), [0, 1, 2].map(|i| p[i] * 1.1 + glow[i] * 1.4))
        })
    }),
    effect(Art, "Scan lines", "\u{E7F4}", 0, &[slide("Distance", 2.0, 40.0, 4.0, " px"), slide("Strength", 0.0, 100.0, 40.0, " %"), switch("Colored dots", false)], |job| {
        let (far, much, dots) = (job.n(0), job.n(1) / 100.0, job.on(2));
        with_place(job, |x, y, p| {
            let dark = 1.0 - much * (0.5 - 0.5 * (y as f32 * TAU / far).cos());
            let own = |at: i32| if dots && x.rem_euclid(3) != at { 1.0 - much * 0.6 } else { 1.0 };
            let [b, g, r] = colours(p);
            with_colours(p, [b * dark * own(2), g * dark * own(1), r * dark * own(0)])
        })
    }),
    // ---- photo ----
    effect(Photo, "Vignette", "\u{E722}", 0, &[slide("Strength", -100.0, 100.0, 55.0, ""), slide("Size", 10.0, 200.0, 100.0, " %"), slide("Softness", 1.0, 100.0, 60.0, " %"), colour("Color", Start::Own(0)), MIDDLE], |job| {
        let (much, size, soft, own, (cx, cy)) = (job.n(0) / 100.0, job.n(1) / 100.0, job.n(2) / 100.0, job.colour(3), job.spot(4));
        let (w, h) = (job.own.w() as f32 / 2.0, job.own.h() as f32 / 2.0);
        let own = if much < 0.0 { own ^ 0xFF_FFFF } else { own };
        with_place(job, |x, y, p| {
            let far = ((x as f32 + 0.5 - cx) / w).hypot((y as f32 + 0.5 - cy) / h) / std::f32::consts::SQRT_2;
            tint(p, own, ease(size * (1.0 - soft * 0.85), size * (1.0 + soft * 0.3), far) * much.abs())
        })
    }),
    effect(Photo, "Glow", "\u{E706}", 300, &[slide("Radius", 1.0, 200.0, 20.0, " px"), slide("Strength", 0.0, 100.0, 50.0, " %"), slide("From brightness", 0.0, 100.0, 30.0, " %")], |job| {
        let (much, from) = (job.n(1) / 100.0, job.n(2) * 2.55);
        let mut all = job.wides();
        rows(&mut all, job.w, |_, row| row.iter_mut().for_each(|p| *p = p.map(|c| c * ease(from - 40.0, from + 40.0, p[0].max(p[1]).max(p[2])))));
        soften_colours(&mut all, job.w, job.n(0) / 2.0);
        job.from_field(&all, |x, y, glow| {
            let p = job.at(x, y);
            let c = colours(p);
            with_colours(p, [0, 1, 2].map(|i| 255.0 - (255.0 - c[i]) * (255.0 - glow[i] * much) / 255.0))
        })
    }),
    effect(Photo, "Soft skin", "\u{E77B}", 40, &[slide("Smoothness", 1.0, 40.0, 12.0, " px"), slide("Strength", 0.0, 100.0, 60.0, " %"), slide("Warmth", 0.0, 100.0, 15.0, " %")], |job| {
        let (much, warm, own) = (job.n(1) / 100.0, job.n(2) / 100.0, job.own);
        let smooth = surface(job, job.n(0), 22.0);
        with_place(job, |x, y, p| {
            let new = tint(p, smooth[(y - own.y0) as usize * own.w() + (x - own.x0) as usize], much);
            let [b, g, r] = colours(new);
            with_colours(p, [b * (1.0 - warm * 0.2), g * (1.0 + warm * 0.02), r * (1.0 + warm * 0.12)])
        })
    }),
    effect(Photo, "Red eyes", "\u{E7B3}", 0, &[slide("Tolerance", 0.0, 100.0, 60.0, " %")], |job| {
        let limit = between(3.2, 1.15, job.n(0) / 100.0);
        job.each(|p| {
            let [b, g, r] = colours(p);
            let rest = (b + g) / 2.0;
            let much = ease(limit, limit * 1.25, r / rest.max(1.0)) * ease(40.0, 70.0, r);
            with_colours(p, [b, g, between(r, rest, much)])
        })
    }),
    effect(Photo, "Color fringes", "\u{E9CA}", 0, &[slide("Strength", -100.0, 100.0, 25.0, ""), MIDDLE], |job| {
        let (much, (cx, cy)) = (job.n(0) / 100.0 * 0.04, job.spot(1));
        job.every(|x, y| {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let at = |by: f32| job.sample(cx + (fx - cx) * (1.0 + by), cy + (fy - cy) * (1.0 + by), Edge::Last);
            let (red, green, blue) = (at(-much), at(0.0), at(much));
            let a = split(green)[3];
            dry(join([split(blue)[0].min(a), split(green)[1], split(red)[2].min(a), a]))
        })
    }),
    effect(Photo, "Old photo", "\u{E81C}", 0, &[slide("Age", 0.0, 100.0, 55.0, " %"), Knob::Seed], |job| {
        let (age, seed) = (job.n(0) / 100.0, job.n(1) as u32);
        let own = job.own;
        with_place(job, |x, y, p| {
            let brown = with_colours(p, [0.70, 0.92, 1.10].map(|by| (light(p) * 0.86 + 26.0) * by));
            let spots = clouds(x as f32 / 90.0, y as f32 / 90.0, 5, 0.6, seed);
            let grain = chance(x, y, seed + 3) - 0.5;
            let u = (x - own.x0) as f32 / own.w() as f32 * 2.0 - 1.0;
            let v = (y - own.y0) as f32 / own.h() as f32 * 2.0 - 1.0;
            let dark = 1.0 - ease(0.7, 1.5, u.hypot(v)) * 0.5 * age;
            let new = tint(p, brown, (age * 1.6).min(1.0));
            with_colours(p, colours(new).map(|c| (c + (spots - 0.5) * 60.0 * age + grain * 26.0 * age) * dark))
        })
    }),
    // ---- object ----
    effect(Object, "Drop shadow", "\u{E7C4}", 300, &[slide("Distance", 0.0, 200.0, 8.0, " px"), Knob::Angle { name: "Direction", start: -45.0 }, slide("Softness", 0.0, 100.0, 10.0, " px"), slide("Strength", 0.0, 100.0, 60.0, " %"), slide("Grow", 0.0, 50.0, 0.0, " px"), colour("Color", Start::Own(0)), switch("Only the shadow", false)], |job| {
        let ((sin, cos), much, own) = (job.n(1).to_radians().sin_cos(), job.n(3) / 100.0, job.colour(5));
        let (dx, dy) = ((cos * job.n(0)).round() as i32, (-sin * job.n(0)).round() as i32);
        let solid = around(job, job.n(4), job.n(2) / 2.0);
        let area = Area::of(job.w, job.h);
        job.every(|x, y| {
            let (sx, sy) = (x - dx, y - dy);
            let shadow = if area.has(sx, sy) { solid[sy as usize * job.w + sx as usize] } else { 0.0 };
            let shadow = own & 0xFF_FFFF | byte(shadow * much) << 24;
            if job.on(6) { shadow } else { lay(shadow, job.at(x, y)) }
        })
    }),
    effect(Object, "Outline", "\u{F158}", 100, &[slide("Width", 1.0, 100.0, 4.0, " px"), slide("Softness", 0.0, 100.0, 0.0, " %"), colour("Color", Start::Front), choice("Place", &["Outside", "Inside"], 0)], |job| {
        let (own, inside) = (job.colour(2), job.on(3));
        let (long, soft) = (job.n(0), job.n(1) / 100.0);
        let far = distances(job, |p| if inside { 255.0 - (p >> 24) as f32 } else { (p >> 24) as f32 });
        job.from_field(&far, |x, y, far| {
            let p = job.at(x, y);
            let line = (1.0 - ease_line(long * (1.0 - soft), long, far)) * 255.0;
            if inside && p >> 24 == 0 { p } else if inside { tint(p, own, line / 255.0) } else { lay(own & 0xFF_FFFF | byte(line) << 24, p) }
        })
    }),
    effect(Object, "Outer glow", "\u{E706}", 300, &[slide("Size", 1.0, 200.0, 24.0, " px"), slide("Strength", 0.0, 100.0, 70.0, " %"), colour("Color", Start::Back)], |job| {
        let (much, own) = (job.n(1) / 45.0, job.colour(2));
        let solid = around(job, job.n(0) / 10.0, job.n(0) / 2.5);
        job.from_field(&solid, |x, y, solid| lay(own & 0xFF_FFFF | byte(solid * much) << 24, job.at(x, y)))
    }),
    effect(Object, "Inner shadow", "\u{E7C4}", 300, &[slide("Distance", 0.0, 100.0, 5.0, " px"), Knob::Angle { name: "Direction", start: -45.0 }, slide("Softness", 0.0, 100.0, 10.0, " px"), slide("Strength", 0.0, 100.0, 60.0, " %"), colour("Color", Start::Own(0))], |job| {
        let ((sin, cos), much, own) = (job.n(1).to_radians().sin_cos(), job.n(3) / 100.0, job.colour(4));
        let (dx, dy) = ((cos * job.n(0)).round() as i32, (-sin * job.n(0)).round() as i32);
        let solid = around(job, 0.0, job.n(2) / 2.0);
        let area = Area::of(job.w, job.h);
        with_place(job, |x, y, p| {
            let (sx, sy) = (x - dx, y - dy);
            let solid = if area.has(sx, sy) { solid[sy as usize * job.w + sx as usize] } else { 0.0 };
            tint(p, own, (1.0 - solid / 255.0) * much)
        })
    }),
    effect(Object, "Soft edges", "\u{E727}", 100, &[slide("Width", 1.0, 100.0, 6.0, " px")], |job| {
        let long = job.n(0);
        let far = distances(job, |p| 255.0 - (p >> 24) as f32);
        job.from_field(&far, |x, y, far| {
            let p = job.at(x, y);
            p & 0xFF_FFFF | byte((p >> 24) as f32 * ease(0.0, 1.0, far / (long + 1.0))) << 24
        })
    }),
    effect(Object, "Color to transparent", "\u{EF3C}", 0, &[colour("Color", Start::Own(0xFF_FFFF)), slide("Tolerance", 0.0, 100.0, 15.0, " %"), slide("Softness", 0.0, 100.0, 20.0, " %")], |job| {
        let (own, from, soft) = (colours(job.colour(0)), job.n(1) * 2.55, job.n(2) * 2.55);
        job.each(|p| {
            let c = colours(p);
            let far = (0..3).map(|i| (c[i] - own[i]).abs()).fold(0.0, f32::max);
            let keep = ((far - from) / soft.max(0.5)).clamp(0.0, 1.0);
            // What of that colour is mixed in at the edges goes, too.
            let new = if keep > 0.02 { [0, 1, 2].map(|i| own[i] + (c[i] - own[i]) / keep.max(0.35)) } else { c };
            with_colours(p, new) & 0xFF_FFFF | byte((p >> 24) as f32 * keep) << 24
        })
    }),
    // ---- draw ----
    effect(Draw, "Clouds", "\u{E753}", 0, &[slide("Size", 4.0, 1000.0, 250.0, " px"), slide("Roughness", 0.0, 100.0, 50.0, " %"), choice("Blend", BLENDS, 0), slide("Strength", 0.0, 100.0, 100.0, " %"), colour("First color", Start::Front), colour("Second color", Start::Back), Knob::Seed], |job| {
        let (size, rough, seed) = (job.n(0), job.n(1) / 100.0, job.n(6) as u32);
        draw(job, |x, y| ease(0.22, 0.78, clouds(x as f32 / size, y as f32 / size, 8, 0.35 + rough * 0.4, seed)))
    }),
    effect(Draw, "Marble", "\u{E81E}", 0, &[slide("Size", 4.0, 1000.0, 120.0, " px"), slide("Turbulence", 0.0, 100.0, 50.0, " %"), choice("Blend", BLENDS, 0), slide("Strength", 0.0, 100.0, 100.0, " %"), colour("First color", Start::Front), colour("Second color", Start::Back), Knob::Seed], |job| {
        let (size, much, seed) = (job.n(0), job.n(1) / 8.0, job.n(6) as u32);
        draw(job, |x, y| {
            let (u, v) = (x as f32 / size, y as f32 / size);
            0.5 + 0.5 * ((u + v * 0.6) * 3.0 + clouds(u, v, 7, 0.55, seed) * much).sin()
        })
    }),
    effect(Draw, "Cells", "\u{E9CA}", 0, &[slide("Size", 4.0, 400.0, 60.0, " px"), slide("Contrast", 0.0, 100.0, 50.0, " %"), choice("Blend", BLENDS, 0), slide("Strength", 0.0, 100.0, 100.0, " %"), colour("First color", Start::Front), colour("Second color", Start::Back), Knob::Seed], |job| {
        let (size, much, seed) = (job.n(0), 0.5 + job.n(1) / 50.0, job.n(6) as u32);
        draw(job, |x, y| {
            let (near, next, _) = nearest(x as f32 / size, y as f32 / size, seed);
            ((next - near) * much * 1.4).min(1.0)
        })
    }),
    effect(Draw, "Checkerboard", "\u{E80A}", 0, &[slide("Size", 1.0, 400.0, 32.0, " px"), Knob::Angle { name: "Turn", start: 0.0 }, choice("Blend", BLENDS, 0), slide("Strength", 0.0, 100.0, 100.0, " %"), colour("First color", Start::Front), colour("Second color", Start::Back)], |job| {
        let (size, (sin, cos)) = (job.n(0), job.n(1).to_radians().sin_cos());
        fine(job, |x, y| {
            let (u, v) = (((x * cos - y * sin) / size).floor() as i32, ((x * sin + y * cos) / size).floor() as i32);
            (u + v).rem_euclid(2) as f32
        })
    }),
    effect(Draw, "Stripes", "\u{E9E9}", 0, &[slide("Distance", 2.0, 400.0, 32.0, " px"), Knob::Angle { name: "Turn", start: 45.0 }, choice("Blend", BLENDS, 0), slide("Strength", 0.0, 100.0, 100.0, " %"), colour("First color", Start::Front), colour("Second color", Start::Back), slide("Width", 1.0, 99.0, 50.0, " %")], |job| {
        let (far, (sin, cos), share) = (job.n(0), job.n(1).to_radians().sin_cos(), job.n(6) / 100.0);
        fine(job, |x, y| (((x * sin + y * cos) / far).rem_euclid(1.0) >= share) as u8 as f32)
    }),
    effect(Draw, "Sun rays", "\u{E706}", 0, &[slide("Rays", 2.0, 120.0, 18.0, ""), Knob::Angle { name: "Turn", start: 0.0 }, choice("Blend", BLENDS, 0), slide("Strength", 0.0, 100.0, 100.0, " %"), colour("First color", Start::Front), colour("Second color", Start::Back), MIDDLE], |job| {
        let (count, turn, (cx, cy)) = (job.n(0).round(), job.n(1).to_radians(), job.spot(6));
        fine(job, |x, y| ((((y - cy).atan2(x - cx) + turn) / TAU * count).rem_euclid(1.0) >= 0.5) as u8 as f32)
    }),
    effect(Draw, "Mandelbrot", "\u{E9D9}", 0, FRACTAL, |job| fractal(job, None)),
    effect(Draw, "Julia", "\u{E9D9}", 0, FRACTAL, |job| fractal(job, Some((job.n(6), job.n(7))))),
];

const FRACTAL: &[Knob] = &[slide("Zoom", 0.0, 16.0, 0.0, ""), slide("Detail", 20.0, 1000.0, 150.0, ""), slide("Color", 0.0, 360.0, 210.0, "°"), Knob::Spot { name: "Look at" }, switch("Inside black", true), slide("Real", -1.5, 1.5, -0.76, ""), slide("Imaginary", -1.5, 1.5, 0.09, "")];
const BLENDS: &[&str] = &["Normal", "Multiply", "Screen", "Overlay", "Soft light", "Difference", "Luminosity"];

fn colours(p: u32) -> [f32; 3] {
    let [b, g, r, _] = split(p);
    [b as f32, g as f32, r as f32]
}

/// Like `each`, for changes that depend on the place, too.
fn with_place(job: &Job, change: impl Fn(i32, i32, u32) -> u32 + Sync) -> Vec<u32> {
    job.every(|x, y| {
        let p = job.at(x, y);
        if p >> 24 == 0 { p } else { change(x, y, p) }
    })
}

/// The average of several places for every pixel.
fn average<F: Fn(usize) -> (f32, f32)>(job: &Job, places: impl Fn(f32, f32) -> (usize, F) + Sync) -> Vec<u32> {
    job.every(|x, y| {
        let (count, place) = places(x as f32 + 0.5, y as f32 + 0.5);
        let mut sum = [0u32; 4];
        for i in 0..count {
            let (sx, sy) = place(i);
            sum.iter_mut().zip(split(job.sample(sx, sy, Edge::Last))).for_each(|(sum, c)| *sum += c);
        }
        let count = count as u32;
        dry(join(sum.map(|c| (c + count / 2) / count)))
    })
}

fn clouds(x: f32, y: f32, levels: u32, rough: f32, seed: u32) -> f32 {
    let (mut sum, mut whole, mut much, mut fine) = (0.0, 0.0, 1.0, 1.0);
    for level in 0..levels {
        sum += drift(x * fine + level as f32 * 17.3, y * fine + level as f32 * 9.1, seed + level) * much;
        whole += much;
        (much, fine) = (much * rough, fine * 2.0);
    }
    sum / whole
}

/// Every new pixel is the average of a round part; sums along the rows make it fast.
fn lens(job: &Job) -> Vec<u32> {
    let (reach, power) = (job.n(0), 1.0 + job.n(1) / 100.0 * 4.0);
    let up: Vec<u32> = (0..256).map(|c| ((c as f32 / 255.0).powf(power) * 65_535.0) as u32).collect();
    let (w, h) = (job.w, job.h);
    // One more than the row is long; differences stay right even when the sums run over.
    let mut sums = vec![[0u32; 4]; (w + 1) * h];
    rows(&mut sums, w + 1, |y, row| {
        for x in 0..w {
            let c = split(wet(job.px[y * w + x])).map(|c| up[c as usize]);
            row[x + 1] = [0, 1, 2, 3].map(|i| row[x][i].wrapping_add(c[i]));
        }
    });
    let far = reach.round() as i32;
    let spans: Vec<i32> = (-far..=far).map(|dy| ((reach + 0.5).powi(2) - (dy * dy) as f32).max(0.0).sqrt() as i32).collect();
    job.every(|x, y| {
        let (mut sum, mut count) = ([0u64; 4], 0u64);
        for (dy, span) in (-far..=far).zip(&spans) {
            let row = &sums[(y + dy).clamp(0, h as i32 - 1) as usize * (w + 1)..][..w + 1];
            let (from, to) = ((x - span).max(0) as usize, (x + span + 1).min(w as i32) as usize);
            (0..4).for_each(|i| sum[i] += row[to][i].wrapping_sub(row[from][i]) as u64);
            count += (to - from) as u64;
        }
        narrow(sum.map(|sum| (sum as f32 / count as f32 / 65_535.0).powf(1.0 / power) * 255.0))
    })
}

/// Softens where colours are alike and leaves edges sharp; first along the rows, then along the columns.
fn surface(job: &Job, radius: f32, limit: f32) -> Vec<u32> {
    let reach = radius.ceil() as i32;
    let near: Vec<f32> = (0..=reach).map(|d| (-(d * d) as f32 / (radius * radius * 0.5)).exp()).collect();
    let alike: Vec<f32> = (0..766).map(|d| (-(d as f32 / 3.0 / limit).powi(2)).exp()).collect();
    let pass = |from: &[u32], wide: usize| {
        let mut out = vec![0; from.len()];
        rows(&mut out, wide, |y, row| {
            if job.is_over() {
                return;
            }
            let from = &from[y * wide..][..wide];
            for (x, out) in row.iter_mut().enumerate() {
                let own = split(from[x]);
                let (mut sum, mut whole) = ([0f32; 4], 0.0);
                for d in -reach..=reach {
                    let Some(p) = usize::try_from(x as i32 + d).ok().and_then(|at| from.get(at)) else { continue };
                    let c = split(*p);
                    let off = c[0].abs_diff(own[0]) + c[1].abs_diff(own[1]) + c[2].abs_diff(own[2]);
                    let much = near[d.unsigned_abs() as usize] * alike[off as usize] * c[3] as f32;
                    (0..3).for_each(|i| sum[i] += c[i] as f32 * much);
                    whole += much;
                }
                *out = if whole > 0.0 { with_colours(from[x], [0, 1, 2].map(|i| sum[i] / whole)) } else { from[x] };
            }
        });
        out
    };
    let turned = crate::blur::flip(&pass(job.px, job.w), job.w);
    let done = crate::blur::flip(&pass(&turned, job.h), job.h);
    job.from_field(&done, |_, _, p| p)
}

fn median(job: &Job) -> Vec<u32> {
    let (reach, share) = (job.n(0).round() as i32, job.n(1) / 100.0);
    let mut out = vec![0; job.own.count()];
    rows(&mut out, job.own.w(), |row, line| {
        if job.is_over() {
            return;
        }
        let y = job.own.y0 + row as i32;
        // How often each value comes in the square around, fine and in groups of sixteen.
        let mut all = [[0i32; 256]; 4];
        let mut groups = [[0i32; 16]; 4];
        let column = |all: &mut [[i32; 256]; 4], groups: &mut [[i32; 16]; 4], x: i32, by: i32| {
            for dy in -reach..=reach {
                for (i, c) in split(job.at(x, y + dy)).into_iter().enumerate() {
                    all[i][c as usize] += by;
                    groups[i][c as usize >> 4] += by;
                }
            }
        };
        (-reach..=reach).for_each(|dx| column(&mut all, &mut groups, job.own.x0 + dx, 1));
        let wanted = (((reach * 2 + 1).pow(2) - 1) as f32 * share) as i32;
        for (x, p) in (job.own.x0..).zip(line) {
            *p = join([0, 1, 2, 3].map(|i| {
                let (mut sum, mut group) = (0, 0);
                while sum + groups[i][group] <= wanted {
                    sum += groups[i][group];
                    group += 1;
                }
                let mut at = group * 16;
                while sum + all[i][at] <= wanted {
                    sum += all[i][at];
                    at += 1;
                }
                at as u32
            }));
            column(&mut all, &mut groups, x - reach, -1);
            column(&mut all, &mut groups, x + reach + 1, 1);
        }
    });
    out
}

fn tilt(job: &Job) -> Vec<u32> {
    let (sharp, (sin, cos), (cx, cy)) = (job.n(1) / 100.0 * job.half(), job.n(2).to_radians().sin_cos(), job.spot(3));
    let (some, full) = (job.blurred(job.n(0) / 5.0), job.blurred(job.n(0) / 2.0));
    let reach = job.half() * 0.9;
    job.every(|x, y| {
        let far = ((x as f32 - cx) * sin + (y as f32 - cy) * cos).abs();
        let much = ease(sharp, sharp + reach, far) * 2.0;
        let at = y as usize * job.w + x as usize;
        let own = wide(job.px[at]);
        let (a, b, t) = if much < 1.0 { (own, some[at], much) } else { (some[at], full[at], much - 1.0) };
        narrow([0, 1, 2, 3].map(|i| between(a[i], b[i], t)))
    })
}

fn unsharp(job: &Job, much: f32, radius: f32, limit: f32) -> Vec<u32> {
    let mut soft = job.field(light);
    soften(&mut soft, job.w, radius);
    job.from_field(&soft, |x, y, soft| {
        let p = job.at(x, y);
        let off = light(p) - soft;
        let off = off * ease(limit * 0.6, limit * 1.4 + 0.01, off.abs()) * much;
        with_colours(p, colours(p).map(|c| c + off))
    })
}

/// The average colour of every square.
fn cells(job: &Job, size: i32) -> (usize, Vec<u32>) {
    let own = job.own;
    let (w, h) = (own.w().div_ceil(size as usize), own.h().div_ceil(size as usize));
    let mut all = vec![0; w * h];
    rows(&mut all, w, |row, line| {
        for (column, p) in line.iter_mut().enumerate() {
            let (x, y) = (own.x0 + column as i32 * size, own.y0 + row as i32 * size);
            let (mut sum, mut count) = ([0u64; 4], 0);
            for y in y..(y + size).min(own.y1) {
                for x in x..(x + size).min(own.x1) {
                    split(wet(job.at(x, y))).iter().zip(&mut sum).for_each(|(c, sum)| *sum += *c as u64);
                    count += 1;
                }
            }
            *p = dry(join(sum.map(|c| ((c + count / 2) / count) as u32)));
        }
    });
    (w, all)
}

/// How far the nearest and the next point are, and where the nearest is. There is one in every square.
fn nearest(x: f32, y: f32, seed: u32) -> (f32, f32, (f32, f32)) {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (mut near, mut next, mut place) = (f32::MAX, f32::MAX, (0.0, 0.0));
    for cy in iy - 1..=iy + 1 {
        for cx in ix - 1..=ix + 1 {
            let (px, py) = (cx as f32 + chance(cx, cy, seed), cy as f32 + chance(cx, cy, seed + 77));
            let far = (px - x).hypot(py - y);
            if far < near {
                (next, near, place) = (near, far, (px, py));
            } else if far < next {
                next = far;
            }
        }
    }
    (near, next, place)
}

fn crystals(job: &Job) -> Vec<u32> {
    let (size, lines, seed) = (job.n(0), job.n(1) / 100.0, job.n(2) as u32);
    let soft = job.blurred(size / 5.0);
    job.every(|x, y| {
        let mut sum = [0.0; 4];
        for (dx, dy) in [(0.25, 0.25), (0.75, 0.75)] {
            let (near, next, (px, py)) = nearest((x as f32 + dx) / size, (y as f32 + dy) / size, seed);
            let (sx, sy) = (((px * size) as i32).clamp(0, job.w as i32 - 1), ((py * size) as i32).clamp(0, job.h as i32 - 1));
            let dark = 1.0 - lines * (1.0 - ease(0.02, 0.10, next - near));
            let p = soft[sy as usize * job.w + sx as usize];
            (0..4).for_each(|i| sum[i] += p[i] * if i < 3 { dark } else { 1.0 } / 2.0);
        }
        narrow(sum)
    })
}

fn glitch(job: &Job) -> Vec<u32> {
    let (much, bands, shift, lines, seed) = (job.n(0) / 100.0, job.n(1), job.n(2) as i32, job.n(3) / 100.0, job.n(4) as u32);
    let own = job.own;
    let high = (own.h() as f32 / bands).max(1.0);
    // Bands of different height, of which only some move.
    let moved = |y: i32| {
        let band = (y - own.y0) as f32 / high;
        let at = (band + drift(band * 0.7, 3.3, seed) * 3.0) as i32;
        if chance(at, 1, seed) < 0.55 { 0 } else { ((chance(at, 2, seed) - 0.5) * much * own.w() as f32 * 0.5) as i32 }
    };
    let wrapped = |x: i32, y: i32| job.at(own.x0 + (x - own.x0).rem_euclid(own.w() as i32), y);
    job.every(|x, y| {
        let from = x + moved(y);
        let (red, green, blue) = (wrapped(from - shift, y), wrapped(from, y), wrapped(from + shift, y));
        let dark = if y % 3 == 0 { 1.0 - lines } else { 1.0 };
        with_colours(green, [(blue & 255) as f32 * dark, (green >> 8 & 255) as f32 * dark, (red >> 16 & 255) as f32 * dark])
    })
}

fn oil(job: &Job) -> Vec<u32> {
    let (reach, levels) = (job.n(0).round() as i32, job.n(1).round() as usize);
    let level: Vec<usize> = (0..256).map(|y| y * (levels - 1) / 255).collect();
    let places = job.field(|p| level[light(p) as usize] as f32);
    let mut out = vec![0; job.own.count()];
    rows(&mut out, job.own.w(), |row, line| {
        if job.is_over() {
            return;
        }
        let y = job.own.y0 + row as i32;
        let mut sums = vec![[0i32; 5]; levels];
        let column = |sums: &mut Vec<[i32; 5]>, x: i32, by: i32| {
            for dy in -reach..=reach {
                let (x, y) = (x.clamp(0, job.w as i32 - 1), (y + dy).clamp(0, job.h as i32 - 1));
                let at = y as usize * job.w + x as usize;
                let sum = &mut sums[places[at] as usize];
                split(job.px[at]).iter().zip(&mut *sum).for_each(|(c, sum)| *sum += *c as i32 * by);
                sum[4] += by;
            }
        };
        (-reach..=reach).for_each(|dx| column(&mut sums, job.own.x0 + dx, 1));
        for (x, p) in (job.own.x0..).zip(line) {
            let most = sums.iter().max_by_key(|sum| sum[4]).copied().unwrap_or_default();
            *p = join([0, 1, 2, 3].map(|i| (most[i] / most[4].max(1)) as u32));
            column(&mut sums, x - reach, -1);
            column(&mut sums, x + reach + 1, 1);
        }
    });
    out
}

/// A less softened picture minus a more softened one: below 0 beside dark lines.
fn differences(job: &Job, near: f32, far: f32) -> Vec<f32> {
    let mut a = job.field(light);
    let mut b = a.clone();
    soften(&mut a, job.w, near);
    soften(&mut b, job.w, far);
    a.iter_mut().zip(b).for_each(|(a, b)| *a -= b);
    a
}

/// How steep the brightness is at every pixel, with its colour.
fn slopes(job: &Job, width: f32) -> Vec<(f32, u32)> {
    let mut soft = job.field(|p| light(p) * (p >> 24) as f32 / 255.0);
    soften(&mut soft, job.w, width * 0.6);
    let (w, h) = (job.w as i32, job.h as i32);
    let mut out = vec![(0.0, 0); soft.len()];
    rows(&mut out, job.w, |y, row| {
        let at = |x: i32, dy: i32| soft[(y as i32 + dy).clamp(0, h - 1) as usize * job.w + x.clamp(0, w - 1) as usize];
        for (x, out) in (0..).zip(row) {
            let across = at(x + 1, -1) + 2.0 * at(x + 1, 0) + at(x + 1, 1) - at(x - 1, -1) - 2.0 * at(x - 1, 0) - at(x - 1, 1);
            let down = at(x - 1, 1) + 2.0 * at(x, 1) + at(x + 1, 1) - at(x - 1, -1) - 2.0 * at(x, -1) - at(x + 1, -1);
            *out = (across.hypot(down) * width.max(1.0).sqrt(), job.px[y * job.w + x as usize]);
        }
    });
    out
}

fn edges(job: &Job) -> Vec<u32> {
    let (much, look) = (job.n(1) / 30.0, job.n(2) as u8);
    let lines = slopes(job, job.n(0));
    job.from_field(&lines, |_, _, (slope, p)| {
        let line = (slope * much / 4.0).min(255.0);
        match look {
            0 => with_colours(p, [line; 3]),
            1 => with_colours(p, [255.0 - line; 3]),
            _ => p & 0xFF_FFFF | byte(line * (p >> 24) as f32 / 255.0) << 24,
        }
    })
}

fn halftone(job: &Job) -> Vec<u32> {
    let (size, turn, kind) = (job.n(0), job.n(1).to_radians(), job.n(2) as u8);
    let soft = job.blurred(size / 3.0);
    let look = |x: f32, y: f32| soft[(y as i32).clamp(0, job.h as i32 - 1) as usize * job.w + (x as i32).clamp(0, job.w as i32 - 1) as usize];
    // How much ink there is at a place, for a grid with its own turn.
    let ink = |x: f32, y: f32, turn: f32, dark: &dyn Fn(Wide) -> f32| {
        let (sin, cos) = turn.sin_cos();
        let (u, v) = ((x * cos - y * sin) / size, (x * sin + y * cos) / size);
        let (mu, mv) = (u.floor() + 0.5, v.floor() + 0.5);
        let back = |u: f32, v: f32| look((u * cos + v * sin) * size, (v * cos - u * sin) * size);
        if kind == 2 {
            let thick = dark(back(u, mv)) / 2.0;
            return (thick * size - (v - mv).abs() * size + 0.5).clamp(0.0, 1.0);
        }
        let reach = (dark(back(mu, mv)) / PI).sqrt() * 1.12;
        (reach * size - (u - mu).hypot(v - mv) * size + 0.5).clamp(0.0, 1.0)
    };
    with_place(job, |x, y, p| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        if kind == 1 {
            let one = |channel: usize, more: f32| 255.0 - 255.0 * ink(x, y, turn + more, &|c| 1.0 - c[channel] / 255.0);
            return with_colours(p, [one(0, PI / 4.0), one(1, PI / 6.0), one(2, -PI / 6.0)]);
        }
        let dark = ink(x, y, turn, &|c| 1.0 - (c[0] * 0.114 + c[1] * 0.587 + c[2] * 0.299) / 255.0);
        if kind == 3 { tint(p | 0xFF_FFFF, narrow(look(x, y)), dark) } else { with_colours(p, [255.0 - 255.0 * dark; 3]) }
    })
}

fn dither(job: &Job) -> Vec<u32> {
    let (size, pattern) = (job.n(1).round().max(1.0) as i32, job.n(2) as u8);
    let (w, mut px) = cells(job, size);
    let colours = crate::files::palette(&px, job.n(0).round() as usize);
    if pattern == 1 {
        const GRID: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
        let far = 255.0 / (colours.len() as f32).cbrt() * 0.6;
        px.iter_mut().enumerate().for_each(|(i, p)| {
            let more = (GRID[i / w % 4 * 4 + i % w % 4] as f32 / 15.0 - 0.5) * far;
            *p = with_colours(*p, self::colours(*p).map(|c| c + more));
        });
    }
    let places = crate::files::reduce((w, px.len() / w), &px, &colours, pattern == 0);
    job.every(|x, y| {
        let at = ((y - job.own.y0) / size) as usize * w + ((x - job.own.x0) / size) as usize;
        colours[places[at] as usize] & 0xFF_FFFF | px[at] & 0xFF00_0000
    })
}

fn ease_line(from: f32, to: f32, x: f32) -> f32 {
    ((x - from) / (to - from + 1.0)).clamp(0.0, 1.0)
}

/// How solid the surroundings are, grown and softened.
fn around(job: &Job, grow: f32, sigma: f32) -> Vec<f32> {
    let mut solid = if grow > 0.0 {
        let mut far = distances(job, |p| (p >> 24) as f32);
        far.iter_mut().for_each(|far| *far = (grow + 0.5 - *far).clamp(0.0, 1.0) * 255.0);
        far
    } else {
        job.field(|p| (p >> 24) as f32)
    };
    // Beyond the picture there is nothing, so nothing may come in from the edges.
    soften(&mut solid, job.w, sigma);
    solid
}

/// How far every pixel is from what is solid (from 0 to 255), exact to parts of a pixel.
fn distances(job: &Job, solid: impl Fn(u32) -> f32 + Sync) -> Vec<f32> {
    const FAR: f32 = 1e12;
    let start = job.field(|p| {
        let much = solid(p) / 255.0;
        if much >= 0.5 { (1.0 - much).powi(2) } else if much > 0.02 { (1.0 - much).powi(2) } else { FAR }
    });
    // Felzenszwalb and Huttenlocher: the lowest of many parabolas, first along columns, then along rows.
    let pass = |all: &mut [f32], wide: usize| {
        rows(all, wide, |_, row| {
            let from = row.to_vec();
            let (mut places, mut ends) = (vec![0usize; wide], vec![0f32; wide + 1]);
            let (mut top, mut has) = (0, false);
            for at in 0..wide {
                if from[at] >= FAR {
                    continue;
                }
                if !has {
                    (places[0], ends[0], ends[1], has) = (at, f32::MIN, f32::MAX, true);
                    continue;
                }
                loop {
                    let old = places[top];
                    let meet = (from[at] + (at * at) as f32 - from[old] - (old * old) as f32) / (2.0 * (at - old) as f32);
                    if meet > ends[top] || top == 0 {
                        top += (meet > ends[top]) as usize;
                        (places[top], ends[top], ends[top + 1]) = (at, meet, f32::MAX);
                        break;
                    }
                    top -= 1;
                }
            }
            if !has {
                return;
            }
            let mut near = 0;
            for (at, out) in row.iter_mut().enumerate() {
                while ends[near + 1] < at as f32 {
                    near += 1;
                }
                *out = (at as f32 - places[near] as f32).powi(2) + from[places[near]];
            }
        });
    };
    let mut turned = crate::blur::flip(&start, job.w);
    pass(&mut turned, job.h);
    let mut all = crate::blur::flip(&turned, job.h);
    pass(&mut all, job.w);
    all.iter_mut().for_each(|far| *far = far.sqrt().min(1e6));
    all
}

/// Two colours, mixed by a number for every pixel and laid over the picture.
fn draw(job: &Job, at: impl Fn(i32, i32) -> f32 + Sync) -> Vec<u32> {
    let way = [Blend::Normal, Blend::Multiply, Blend::Screen, Blend::Overlay, Blend::SoftLight, Blend::Difference, Blend::Luminosity][job.n(2) as usize];
    let (first, second, strength) = (job.colour(4), job.colour(5), byte(job.n(3) * 2.55));
    job.every(|x, y| {
        let own = mix(first, second, byte(at(x, y) * 255.0));
        dry(way.onto(wet(job.at(x, y)), own, strength))
    })
}

/// The same for hard edges, with sixteen looks for every pixel.
fn fine(job: &Job, at: impl Fn(f32, f32) -> f32 + Sync) -> Vec<u32> {
    draw(job, |x, y| (0..16).map(|i| at(x as f32 + ((i % 4) as f32 + 0.5) / 4.0, y as f32 + ((i / 4) as f32 + 0.5) / 4.0)).sum::<f32>() / 16.0)
}

fn fractal(job: &Job, own: Option<(f32, f32)>) -> Vec<u32> {
    let (zoom, most, turn, black) = ((job.n(0) as f64).exp2(), job.n(1) as u32, job.n(2) / 60.0, job.on(5));
    let step = if own.is_some() { 1.6 } else { 1.3 } / zoom / job.half() as f64;
    // The best known place of each is in the middle at first.
    let start = if own.is_some() { (0.0, 0.0) } else { (-0.743_643_887, 0.131_825_904) };
    let far = 1.0 - (-(job.n(0) as f64)).exp2();
    let look = if own.is_some() { start } else { (between64(-0.6, start.0, far), start.1 * far) };
    let (sx, sy) = (job.n(3) as f64, job.n(4) as f64);
    let own_area = job.own;
    let (mx, my) = ((own_area.x0 + own_area.x1) as f64 / 2.0, (own_area.y0 + own_area.y1) as f64 / 2.0);
    let one = |x: f64, y: f64| {
        let place = (look.0 + sx * 1.5 / zoom + (x - mx) * step, look.1 + sy * 1.5 / zoom + (y - my) * step);
        let (mut z, c) = own.map_or(((0.0, 0.0), place), |(re, im)| (place, (re as f64, im as f64)));
        for count in 0..most {
            let (a, b) = (z.0 * z.0, z.1 * z.1);
            if a + b > 256.0 {
                let smooth = count as f32 + 1.0 - ((a + b).ln() as f32 / 2.0).log2() + 3.0;
                let t = smooth.max(0.0).sqrt() * 0.55;
                return from_hsv([turn + t, 0.75 - 0.35 * (t * 1.7).sin().abs(), (0.35 + 0.65 * (t * 1.3).sin().abs()).min(1.0)]);
            }
            z = (a - b + c.0, 2.0 * z.0 * z.1 + c.1);
        }
        if black { 0xFF00_0000 } else { 0 }
    };
    job.every(|x, y| {
        if job.is_over() {
            return 0;
        }
        let four = [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)].map(|(dx, dy)| scale(wet(one(x as f64 + dx, y as f64 + dy)), 64));
        let sum = four.iter().map(|p| split(*p)).fold([0; 4], |sum: [u32; 4], p| [0, 1, 2, 3].map(|i| sum[i] + p[i]));
        dry(join(sum.map(|c| c.min(255))))
    })
}

fn between64(a: f64, b: f64, at: f64) -> f64 {
    a + (b - a) * at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effect::try_out;

    /// A solid square in the middle of nothing.
    fn square() -> Vec<u32> {
        (0..100 * 100).map(|i| if (30..70).contains(&(i % 100)) && (30..70).contains(&(i / 100)) { 0xFF33_66AA } else { 0 }).collect()
    }

    #[test]
    fn an_outline_is_as_wide_as_asked() {
        let out = try_out("Outline", &square(), 100, |values| values.n[0] = 5.0);
        let row = &out[50 * 100..51 * 100];
        assert_eq!((row[24] >> 24, row[25], row[29], row[30], row[74], row[75] >> 24), (0, 0xFF20_40FF, 0xFF20_40FF, 0xFF33_66AA, 0xFF20_40FF, 0));
        // Round at the corners.
        assert!(out[26 * 100 + 26] >> 24 < 90 && out[27 * 100 + 27] >> 24 > 200);
        let inside = try_out("Outline", &square(), 100, |values| (values.n[0], values.n[3]) = (3.0, 1.0));
        assert_eq!((inside[50 * 100 + 29], inside[50 * 100 + 30], inside[50 * 100 + 32], inside[50 * 100 + 34]), (0, 0xFF20_40FF, 0xFF20_40FF, 0xFF33_66AA));
    }

    #[test]
    fn a_shadow_falls_where_it_should() {
        let out = try_out("Drop shadow", &square(), 100, |values| values.n[..4].copy_from_slice(&[14.142, -45.0, 0.0, 100.0]));
        assert_eq!((out[50 * 100 + 50], out[75 * 100 + 75], out[25 * 100 + 25]), (0xFF33_66AA, 0xFF00_0000, 0));
    }

    #[test]
    fn the_median_removes_single_dots() {
        let mut px = vec![0xFF80_8080; 50 * 50];
        px[25 * 50 + 25] = 0xFFFF_FFFF;
        assert!(try_out("Median", &px, 50, |values| values.n[0] = 2.0).iter().all(|p| *p == 0xFF80_8080));
    }

    #[test]
    fn pixels_become_squares_of_one_colour() {
        let px: Vec<u32> = (0..64 * 64).map(|i| 0xFF00_0000 | (i % 64 * 4)).collect();
        let out = try_out("Pixelate", &px, 64, |values| values.n[0] = 16.0);
        assert!((0..16).all(|x| out[x] == out[0]) && out[16] != out[0]);
        assert_eq!(out[0] & 255, 30);
    }

    #[test]
    fn surfaces_get_smooth_and_edges_stay() {
        let px: Vec<u32> = (0..80 * 40).map(|i| if i % 80 < 40 { 0xFF20_2020 + (i % 3) * 0x04_0404 } else { 0xFFE0_E0E0 }).collect();
        let out = try_out("Surface blur", &px, 80, |_| ());
        assert!((colours(out[20 * 80 + 20])[0] - colours(out[20 * 80 + 21])[0]).abs() <= 1.0);
        assert!(colours(out[20 * 80 + 39])[0] < 50.0 && colours(out[20 * 80 + 40])[0] > 210.0);
    }

    /// Writes a picture with every effect: `SHEET=in.png,out.png`.
    #[test]
    #[ignore]
    fn sheet() {
        let names = std::env::var("SHEET").unwrap();
        let (from, to) = names.split_once(',').unwrap();
        let picture = crate::files::open(std::path::Path::new(from)).unwrap();
        let (w, h) = (300, 200);
        let whole = picture.state.merged(picture.whole());
        let px = crate::sizes::resize(&whole, (picture.state.w, picture.state.h), (w, h), Default::default());
        let object: Vec<u32> = px.iter().enumerate().map(|(i, p)| if (i % w) as f32 / 1.5 - 100.0 < 1e9 && ((i % w) as f32 - 150.0).hypot((i / w) as f32 - 100.0) < 70.0 { *p } else { 0 }).collect();
        let all: Vec<&Effect> = crate::effect::all().filter(|effect| effect.group != Group::Adjust).collect();
        let (columns, step) = (8, (w + 8, h + 8));
        let lines = all.len().div_ceil(columns);
        let mut sheet = vec![0xFFFF_FFFFu32; columns * step.0 * lines * step.1];
        for (i, effect) in all.iter().enumerate() {
            let from = if effect.group == Object { &object } else { &px };
            let started = std::time::Instant::now();
            let out = try_out(effect.name, from, w, |_| ());
            println!("{i:3} {} {:?}", effect.name, started.elapsed());
            let (left, top) = (i % columns * step.0, i / columns * step.1);
            out.chunks(w).enumerate().for_each(|(y, row)| row.iter().enumerate().for_each(|(x, p)| {
                let at = &mut sheet[(top + y) * columns * step.0 + left + x];
                *at = lay(*at, *p);
            }));
        }
        let picture = crate::picture::Picture::from_pixels(columns * step.0, lines * step.1, &sheet, "");
        crate::files::save(std::path::Path::new(to), &picture.state, picture.whole(), &Default::default(), 96.0).unwrap();
    }

    /// How long each takes for a picture of a whole 4K screen.
    #[test]
    #[ignore]
    fn speed() {
        let (w, h) = (3840, 2160);
        let px: Vec<u32> = (0..w * h).map(|i| 0xFF00_0000 | ((i % w) as u32 / 15) << 16 | ((i / w) as u32 / 9) << 8 | (i as u32 * 7 & 63)).collect();
        for effect in crate::effect::all() {
            let started = std::time::Instant::now();
            let out = try_out(effect.name, &px, w, |_| ());
            println!("{:>6} ms  {} {:?}", started.elapsed().as_millis(), effect.name, out.len() / w);
        }
    }
}
