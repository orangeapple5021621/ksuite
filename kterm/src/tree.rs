//! How a tab is divided between its shells.

use kit::Rect;

#[derive(Clone, PartialEq, Debug)]
pub enum Node {
    Pane(usize),
    Split(Box<Split>),
}

#[derive(Clone, PartialEq, Debug)]
pub struct Split {
    pub down: bool,
    /// How much of the room the first half gets.
    part: f32,
    halves: [Node; 2],
}

/// The line between two halves, and what it divides. `path` leads to its split.
#[derive(Clone, PartialEq, Debug)]
pub struct Divider {
    pub path: Vec<usize>,
    pub line: Rect,
    pub down: bool,
    whole: Rect,
}

impl Divider {
    /// How much the first half gets when the line is dragged to a place.
    pub fn part(&self, x: f32, y: f32) -> f32 {
        if self.down { (y - self.whole.y) / self.whole.h } else { (x - self.whole.x) / self.whole.w }
    }
}

const LINE: f32 = 1.0;

impl Node {
    pub fn panes(&self) -> Vec<usize> {
        match self {
            Node::Pane(id) => vec![*id],
            Node::Split(split) => split.halves.iter().flat_map(Node::panes).collect(),
        }
    }

    pub fn areas(&self, area: Rect) -> (Vec<(usize, Rect)>, Vec<Divider>) {
        let (mut panes, mut lines) = (Vec::new(), Vec::new());
        self.share(area, &mut Vec::new(), &mut panes, &mut lines);
        (panes, lines)
    }

    fn share(&self, area: Rect, path: &mut Vec<usize>, panes: &mut Vec<(usize, Rect)>, lines: &mut Vec<Divider>) {
        let split = match self {
            Node::Pane(id) => return panes.push((*id, area)),
            Node::Split(split) => split,
        };
        let (first, line, second) = if split.down {
            let high = ((area.h - LINE) * split.part).round();
            let line = Rect::new(area.x, area.y + high, area.w, LINE);
            (Rect { h: high, ..area }, line, Rect { y: line.bottom(), h: area.h - high - LINE, ..area })
        } else {
            let wide = ((area.w - LINE) * split.part).round();
            let line = Rect::new(area.x + wide, area.y, LINE, area.h);
            (Rect { w: wide, ..area }, line, Rect { x: line.right(), w: area.w - wide - LINE, ..area })
        };
        lines.push(Divider { path: path.clone(), line, down: split.down, whole: area });
        for (i, (half, area)) in split.halves.iter().zip([first, second]).enumerate() {
            path.push(i);
            half.share(area, path, panes, lines);
            path.pop();
        }
    }

    /// Puts a new pane beside or below another one.
    pub fn split(&mut self, at: usize, new: usize, down: bool) {
        match self {
            Node::Pane(id) if *id == at => *self = Node::Split(Box::new(Split { down, part: 0.5, halves: [Node::Pane(at), Node::Pane(new)] })),
            Node::Pane(_) => {}
            Node::Split(split) => split.halves.iter_mut().for_each(|half| half.split(at, new, down)),
        }
    }

    /// What is left without a pane.
    pub fn without(self, gone: usize) -> Option<Self> {
        match self {
            Node::Pane(id) => (id != gone).then_some(self),
            Node::Split(split) => {
                let Split { down, part, halves: [first, second] } = *split;
                match (first.without(gone), second.without(gone)) {
                    (Some(first), Some(second)) => Some(Node::Split(Box::new(Split { down, part, halves: [first, second] }))),
                    (first, second) => first.or(second),
                }
            }
        }
    }

    pub fn set(&mut self, path: &[usize], to: f32) {
        if let Node::Split(split) = self {
            match path {
                [] => split.part = to.clamp(0.08, 0.92),
                [next, rest @ ..] => split.halves[*next].set(rest, to),
            }
        }
    }

    /// Gives a pane more or less room. The split closest to it that goes the right way decides.
    pub fn grow(&mut self, id: usize, down: bool, by: f32) -> bool {
        let Node::Split(split) = self else { return false };
        let Some(half) = split.halves.iter().position(|half| half.panes().contains(&id)) else { return false };
        if split.halves[half].grow(id, down, by) {
            return true;
        }
        if split.down == down {
            split.part = (split.part + if half == 0 { by } else { -by }).clamp(0.08, 0.92);
        }
        split.down == down
    }
}

/// The pane one gets to from another one in a direction.
pub fn beside(areas: &[(usize, Rect)], from: usize, (right, down): (f32, f32)) -> Option<usize> {
    let here = areas.iter().find(|(id, _)| *id == from)?.1;
    let (x, y) = here.centre();
    let ahead = |area: &Rect| (area.centre().0 - x) * right + (area.centre().1 - y) * down;
    let touches = |area: &Rect| if right != 0.0 { area.y < here.bottom() && area.bottom() > here.y } else { area.x < here.right() && area.right() > here.x };
    // The closest one, and of several that are as close the first.
    let away = |area: &Rect| {
        let gap = if right > 0.0 { area.x - here.right() } else if right < 0.0 { here.x - area.right() } else if down > 0.0 { area.y - here.bottom() } else { here.y - area.bottom() };
        gap.abs() * 1000.0 + (area.x - here.x).abs() + (area.y - here.y).abs()
    };
    let all = areas.iter().filter(|(id, area)| *id != from && ahead(area) > 1.0 && touches(area));
    all.min_by(|a, b| away(&a.1).total_cmp(&away(&b.1))).map(|(id, _)| *id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> Node {
        // 1 | 2
        //   | 3 | 4
        let mut tree = Node::Pane(1);
        tree.split(1, 2, false);
        tree.split(2, 3, true);
        tree.split(3, 4, false);
        tree
    }

    #[test]
    fn panes_share_the_room_without_gaps() {
        let whole = Rect::new(10.0, 40.0, 801.0, 601.0);
        let (panes, lines) = tree().areas(whole);
        assert_eq!((panes.iter().map(|(id, _)| *id).collect::<Vec<_>>(), lines.len()), (vec![1, 2, 3, 4], 3));
        let all: f32 = panes.iter().map(|(_, area)| area.w * area.h).chain(lines.iter().map(|line| line.line.w * line.line.h)).sum();
        assert_eq!(all, whole.w * whole.h);
        assert_eq!(panes[1].1.right(), whole.right());
        assert_eq!(panes[3].1.bottom(), whole.bottom());
    }

    #[test]
    fn neighbours_are_found() {
        let (panes, _) = tree().areas(Rect::new(0.0, 0.0, 800.0, 600.0));
        let go = |from, way| beside(&panes, from, way);
        assert_eq!((go(1, (1.0, 0.0)), go(4, (-1.0, 0.0)), go(3, (0.0, -1.0)), go(2, (0.0, 1.0)), go(1, (0.0, 1.0)), go(3, (-1.0, 0.0))), (Some(2), Some(3), Some(2), Some(3), None, Some(1)));
    }

    #[test]
    fn closing_and_growing() {
        let mut tree = tree();
        assert!(tree.grow(4, false, 0.1) && tree.grow(4, true, 0.2) && !Node::Pane(1).grow(1, true, 0.1));
        let (panes, _) = tree.areas(Rect::new(0.0, 0.0, 801.0, 601.0));
        assert_eq!((panes[3].1.w, panes[3].1.h), (239.0, 420.0));
        tree.set(&[1, 1], 5.0);
        assert!(tree.areas(Rect::new(0.0, 0.0, 801.0, 601.0)).0[3].1.w < 40.0);
        let left = tree.without(3).unwrap();
        assert_eq!(left.panes(), [1, 2, 4]);
        assert_eq!(left.without(1).unwrap().without(4), Some(Node::Pane(2)));
        assert_eq!(Node::Pane(2).without(2), None);
    }
}
