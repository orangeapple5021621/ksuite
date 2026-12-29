//! The signs of the tools, drawn from lines in a square of 24.

use crate::area::Area;
use crate::editor::Tool;
use crate::path::{curve, line, Dash, End, Path, Pen, Point};
use kit::{Canvas, Color};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const SIDE: f32 = 22.0;

/// Reads outlines as SVG files have them. Arcs are parts of circles only.
fn outlines(d: &str) -> Vec<Vec<Point>> {
    let mut words = Vec::new();
    let mut number = String::new();
    for c in d.chars().chain([' ']) {
        let ends = !(c.is_ascii_digit() || c == '.' && !number.contains('.'));
        if ends && !number.is_empty() && number != "-" {
            words.push(Err(number.parse::<f32>().unwrap_or(0.0)));
            number.clear();
        }
        match c {
            _ if c.is_ascii_alphabetic() => words.push(Ok(c)),
            '-' | '.' | '0'..='9' => number.push(c),
            _ => {}
        }
    }
    let (mut all, mut at, mut words) = (Vec::<Vec<Point>>::new(), (0.0, 0.0), words.into_iter().peekable());
    let mut command = 'M';
    while words.peek().is_some() {
        if let Some(Ok(new)) = words.peek() {
            command = *new;
            words.next();
        }
        let back = if command.is_ascii_lowercase() { at } else { (0.0, 0.0) };
        let mut next = || words.next().and_then(Result::err).unwrap_or(0.0);
        let place = |next: &mut dyn FnMut() -> f32| (back.0 + next(), back.1 + next());
        match command.to_ascii_uppercase() {
            'M' => {
                at = place(&mut next);
                all.push(vec![at]);
                command = if command == 'm' { 'l' } else { 'L' };
                continue;
            }
            'Z' => {
                if let Some(last) = all.last_mut() {
                    at = last[0];
                    last.push(at);
                }
                continue;
            }
            _ => {}
        }
        let Some(last) = all.last_mut() else { break };
        match command.to_ascii_uppercase() {
            'L' => at = place(&mut next),
            'H' => at.0 = back.0 + next(),
            'V' => at.1 = back.1 + next(),
            'C' => {
                let (a, b, to) = (place(&mut next), place(&mut next), place(&mut next));
                last.extend(curve(at, a, b, to));
                at = to;
            }
            'A' => {
                let (radius, _, _, large, sweep) = (next(), next(), next(), next() > 0.5, next() > 0.5);
                let to = place(&mut next);
                last.extend(arc(at, to, radius, large, sweep));
                at = to;
            }
            _ => break,
        }
        last.push(at);
    }
    all
}

fn arc(from: Point, to: Point, radius: f32, large: bool, sweep: bool) -> Vec<Point> {
    let (dx, dy) = ((to.0 - from.0) / 2.0, (to.1 - from.1) / 2.0);
    let half = dx.hypot(dy).max(1e-4);
    let radius = radius.max(half);
    let far = (radius * radius - half * half).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let middle = (from.0 + dx - dy / half * far, from.1 + dy + dx / half * far);
    let turn = |p: Point| (p.1 - middle.1).atan2(p.0 - middle.0);
    let start = turn(from);
    let mut way = turn(to) - start;
    if sweep && way < 0.0 { way += std::f32::consts::TAU }
    if !sweep && way > 0.0 { way -= std::f32::consts::TAU }
    const STEPS: i32 = 12;
    (1..STEPS).map(|i| (start + way * i as f32 / STEPS as f32).sin_cos()).map(|(sin, cos)| (middle.0 + cos * radius, middle.1 + sin * radius)).collect()
}

/// Lines, and what is filled.
fn drawing(tool: Tool) -> (&'static str, &'static str) {
    match tool {
        Tool::Rect | Tool::Ellipse => ("", ""),
        Tool::Lasso => ("M7.6 14.6 C5 13.6 3.6 11.9 3.6 9.9 C3.6 6.6 7.4 4 12 4 C16.6 4 20.4 6.6 20.4 9.9 C20.4 13.2 16.6 15.8 12 15.8 C11.4 15.8 10.9 15.8 10.4 15.7 M8.9 13.2 a1.9 1.9 0 1 0 0.02 0 M7.6 16.6 C8 18.4 7 20 5 20.4", ""),
        Tool::Wand => ("M4 20 L13.4 10.6 M16.6 3.4 V9 M13.8 6.2 H19.4 M19.6 12.6 V16 M17.9 14.3 H21.3 M9.4 3.8 V6.8 M7.9 5.3 H10.9", ""),
        Tool::Move => ("M12 3.4 V20.6 M3.4 12 H20.6 M9.4 6 L12 3.4 L14.6 6 M9.4 18 L12 20.6 L14.6 18 M6 9.4 L3.4 12 L6 14.6 M18 9.4 L20.6 12 L18 14.6", ""),
        Tool::MoveMask => ("M12 8 V16 M8 12 H16", ""),
        Tool::Zoom => ("M10.5 4 a6.5 6.5 0 1 0 0.02 0 M15.4 15.4 L20.4 20.4 M10.5 7.8 V13.2 M7.8 10.5 H13.2", ""),
        Tool::Hand => ("M7.6 13.4 V6.6 a1.25 1.25 0 0 1 2.5 0 V11 V4.9 a1.25 1.25 0 0 1 2.5 0 V11 V5.9 a1.25 1.25 0 0 1 2.5 0 V11.6 V8.4 a1.25 1.25 0 0 1 2.5 0 V15.2 C17.6 18.6 15.4 20.8 12.4 20.8 C9.8 20.8 8.3 19.8 7 17.8 L4.4 13.8 C3.7 12.5 5.2 11.2 6.4 12.2 L7.6 13.4", ""),
        Tool::Fill => ("M4.6 12.4 L11.4 5.6 L18.6 12.8 L12.6 18.8 a1.6 1.6 0 0 1 -2.3 0 L4.6 13.2 Z M11.4 5.6 L8.6 2.8 M20 15.6 C21.2 17.2 21.6 18 21.6 18.8 a1.6 1.6 0 0 1 -3.2 0 C18.4 18 18.8 17.2 20 15.6", "M4.6 12.6 H18.4 L12.6 18.8 H10.3 Z"),
        Tool::Gradient => ("M5.5 4 H18.5 a1.5 1.5 0 0 1 1.5 1.5 V18.5 a1.5 1.5 0 0 1 -1.5 1.5 H5.5 a1.5 1.5 0 0 1 -1.5 -1.5 V5.5 a1.5 1.5 0 0 1 1.5 -1.5 M14 6 V6.4 M14 9.6 V10 M14 13.2 V13.6 M14 16.8 V17.2 M17 7.8 V8.1 M17 11.4 V11.7 M17 15 V15.3", "M4 4.8 H11 V19.2 H4 Z"),
        Tool::Brush => ("M19.9 4.1 a1.7 1.7 0 0 0 -2.4 0 L9.8 12.4 L12.2 14.8 L19.9 6.5 a1.7 1.7 0 0 0 0 -2.4 M9.4 12.8 C6.6 12.4 5.2 14.2 5 16.6 C4.9 17.8 4.3 18.7 3.4 19.3 C6.6 20.4 11.6 20 11.8 15.2", ""),
        Tool::Eraser => ("M8.6 19.6 L3.9 14.9 a1.5 1.5 0 0 1 0 -2.1 L12.8 3.9 a1.5 1.5 0 0 1 2.1 0 L20 9 a1.5 1.5 0 0 1 0 2.1 L11.5 19.6 M8.4 8.4 L15.6 15.6 M8.6 19.6 H20.4", ""),
        Tool::Pencil => ("M4 20 L5.2 15.4 L15.9 4.7 a1.8 1.8 0 0 1 2.5 0 L19.3 5.6 a1.8 1.8 0 0 1 0 2.5 L8.6 18.8 Z M13.8 6.8 L17.2 10.2", ""),
        Tool::Pick => ("M13 7.6 L5.6 15 C4.9 15.7 5.2 17 4.6 18 L3.8 20.2 L6 19.4 C7 18.8 8.3 19.1 9 18.4 L16.4 11 M11.4 6 L18 12.6 M13.9 8.5 L17.2 4.2 a2.1 2.1 0 0 1 2.9 2.9 L15.5 10.1", ""),
        Tool::Clone => ("M9.7 13.4 C10.4 11 8.3 9.6 8.3 7.2 a3.7 3.7 0 0 1 7.4 0 C15.7 9.6 13.6 11 14.3 13.4 H17.8 a1.6 1.6 0 0 1 1.6 1.6 V17.2 H4.6 V15 a1.6 1.6 0 0 1 1.6 -1.6 Z M5.6 20.4 H18.4", ""),
        Tool::Recolour => ("M12 3.6 C15.2 7.6 17.6 10.4 17.6 14 a5.6 5.6 0 0 1 -11.2 0 C6.4 10.4 8.8 7.6 12 3.6 Z", "M12 4 C15.2 7.6 17.6 10.4 17.6 14 a5.6 5.6 0 0 1 -5.6 5.6 Z"),
        Tool::Text => ("M5 7 V4.6 H19 V7 M12 4.6 V19.4 M9.2 19.4 H14.8", ""),
        Tool::Line => ("M4.4 18.4 C9 2 15 22 19.6 5.6", "M3 18.4 a1.6 1.6 0 1 0 3.2 0 a1.6 1.6 0 1 0 -3.2 0 Z M18 5.6 a1.6 1.6 0 1 0 3.2 0 a1.6 1.6 0 1 0 -3.2 0 Z"),
        Tool::Shape => ("M4.6 9.6 H13.6 V18.6 a1 1 0 0 1 -1 1 H5.6 a1 1 0 0 1 -1 -1 Z M9.6 9.4 a5.4 5.4 0 1 1 4.2 5.1", ""),
    }
}

/// The sign as a square of so many pixels.
fn mask(tool: Tool, side: usize) -> Vec<u8> {
    let size = side as f32 / 24.0;
    let pen = |dash| Pen { wide: 1.55 * size, dash, ends: [End::Round; 2], sharp: false };
    let up = |points: Vec<Point>| points.into_iter().map(|(x, y)| (x * size, y * size)).collect::<Vec<_>>();
    let (lines, filled) = drawing(tool);
    let mut all: Vec<Vec<Point>> = outlines(lines).into_iter().flat_map(|points| line(&up(points), false, &pen(Dash::None)).0).collect();
    all.extend(outlines(filled).into_iter().map(up).map(|mut points| {
        let turn: f32 = points.iter().zip(points.iter().cycle().skip(1)).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
        if turn < 0.0 {
            points.reverse();
        }
        points
    }));
    let around = match tool {
        Tool::Rect | Tool::MoveMask => Some(Path::rect(3.8, 3.8, 20.2, 20.2)),
        Tool::Ellipse => Some(Path::ellipse(3.6, 3.6, 20.4, 20.4)),
        _ => None,
    };
    if let Some(mut around) = around {
        all.extend(line(&up(around.0.remove(0)), true, &pen(Dash::Dash)).0);
    }
    let found = Path(all).fill(Area::of(side, side), false);
    (0..side * side).map(|i| found.at((i % side) as i32, (i / side) as i32)).collect()
}

thread_local! {
    static KNOWN: RefCell<HashMap<(u8, usize), Rc<Vec<u8>>>> = RefCell::default();
}

/// Draws the sign of a tool around a point.
pub fn draw(c: &mut Canvas, tool: Tool, (x, y): (f32, f32), color: Color) {
    let side = (SIDE * c.scale).round() as usize;
    let mask = KNOWN.with_borrow_mut(|known| known.entry((tool as u8, side)).or_insert_with(|| mask(tool, side).into()).clone());
    let corner = |at: f32| (at * c.scale - side as f32 / 2.0).round() as i32;
    let (left, top) = (corner(x), corner(y));
    c.mask(&mask, side as i32, left, top, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_are_read() {
        assert_eq!(outlines("M1 2 L3-4 h2v.5 Z"), [[(1.0, 2.0), (3.0, -4.0), (5.0, -4.0), (5.0, -3.5), (1.0, 2.0)]]);
        let round = outlines("M0 0 a5 5 0 0 1 10 0");
        assert!(round[0].iter().all(|(x, y)| ((x - 5.0).hypot(*y) - 5.0).abs() < 0.01 && *y < 0.01));
        for (tool, ..) in Tool::ALL {
            let ink = mask(tool, SIDE as usize).iter().filter(|a| **a > 100).count();
            assert!((30..260).contains(&ink), "{tool:?} {ink}");
        }
    }
}
