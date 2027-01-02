//! Where the icons of the desktop sit: on a grid that fills up downwards, column by column.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Column and row, counted from the upper left.
pub type Seat = (i32, i32);

pub const SIDES: [i32; 3] = [96, 48, 32];

/// The desktop as it was left.
#[derive(Clone, Debug, PartialEq)]
pub struct Seats {
    /// How large the icons are.
    pub side: i32,
    /// Always in order and without gaps, wherever they are dropped.
    pub arranged: bool,
    pub shown: bool,
    kept: HashMap<String, Seat>,
}

impl Default for Seats {
    fn default() -> Self {
        Self { side: SIDES[1], arranged: false, shown: true, kept: HashMap::new() }
    }
}

fn file() -> PathBuf {
    kit::settings::folder().join("desktop.txt")
}

impl Seats {
    pub fn load() -> Self {
        std::fs::read_to_string(file()).map_or_else(|_| Self::default(), |text| Self::parse(&text))
    }

    pub fn save(&self) {
        let fresh = file().with_extension("new");
        let _ = std::fs::write(&fresh, self.write()).and_then(|_| std::fs::rename(&fresh, file()));
    }

    fn parse(text: &str) -> Self {
        let mut seats = Self::default();
        for (word, rest) in text.lines().filter_map(|line| line.split_once(' ')) {
            match word {
                "side" => seats.side = rest.parse().ok().filter(|side| SIDES.contains(side)).unwrap_or(seats.side),
                "arranged" => seats.arranged = rest == "yes",
                "shown" => seats.shown = rest != "no",
                "seat" => {
                    let mut parts = rest.splitn(3, ' ');
                    let mut number = || parts.next()?.parse::<i32>().ok().filter(|number| *number >= 0);
                    if let (Some(column), Some(row), Some(name)) = (number(), number(), parts.next()) {
                        seats.kept.insert(name.into(), (column, row));
                    }
                }
                _ => {}
            }
        }
        seats
    }

    fn write(&self) -> String {
        let word = |on| if on { "yes" } else { "no" };
        let mut kept: Vec<_> = self.kept.iter().map(|(name, (column, row))| (column, row, name)).collect();
        kept.sort();
        let seats: String = kept.into_iter().map(|(column, row, name)| format!("seat {column} {row} {name}\n")).collect();
        format!("side {}\narranged {}\nshown {}\n{seats}", self.side, word(self.arranged), word(self.shown))
    }

    /// Takes over an arrangement from elsewhere. Two that want the same seat sit next to each other.
    pub fn adopt(&mut self, mut wanted: Vec<(String, Seat)>, grid: Seat) {
        wanted.sort_by_key(|(name, (column, row))| (*column, *row, name.clone()));
        let mut taken = HashSet::new();
        self.kept.clear();
        for (name, (column, row)) in wanted {
            let seat = nearest_free(&taken, (column.clamp(0, grid.0 - 1), row.clamp(0, grid.1 - 1)), grid);
            taken.insert(seat);
            self.kept.insert(name, seat);
        }
    }

    /// Finds a seat for each of `names`. Those that never had one get the first that is free, or one near `landing`,
    /// and keep it. Whoever's seat is off the grid sits elsewhere until the screen is large enough again.
    pub fn assign(&mut self, names: &[&str], grid: Seat, landing: Option<Seat>) -> Vec<Seat> {
        let on_it = |(column, row): &Seat| *column < grid.0 && *row < grid.1;
        let known = |name: &&str| self.kept.get(*name).copied().filter(|_| !self.arranged);
        let mut taken = HashSet::new();
        let mut seats: Vec<Option<Seat>> = names.iter().map(|name| known(name).filter(|seat| on_it(seat) && taken.insert(*seat))).collect();
        for (name, seat) in names.iter().zip(&mut seats).filter(|(_, seat)| seat.is_none()) {
            let is_new = !self.kept.contains_key(*name);
            let near = landing.filter(|_| is_new && !self.arranged);
            let found = near.map_or_else(|| first_free(&taken, grid.1), |near| nearest_free(&taken, near, grid));
            taken.insert(found);
            *seat = Some(found);
            if is_new && !self.arranged {
                self.kept.insert(name.to_string(), found);
            }
        }
        seats.into_iter().flatten().collect()
    }

    /// Moves `moved` by as many columns and rows. Where somebody else sits, the nearest free seat is taken.
    pub fn shift(&mut self, names: &[&str], seats: &[Seat], moved: &HashSet<usize>, by: Seat, grid: Seat) {
        let mut taken: HashSet<Seat> = (0..names.len()).filter(|i| !moved.contains(i)).map(|i| seats[i]).collect();
        let mut order: Vec<usize> = moved.iter().copied().filter(|i| *i < names.len()).collect();
        order.sort_by_key(|i| seats[*i]);
        for i in order {
            let wanted = ((seats[i].0 + by.0).clamp(0, grid.0 - 1), (seats[i].1 + by.1).clamp(0, grid.1 - 1));
            let found = nearest_free(&taken, wanted, grid);
            taken.insert(found);
            self.kept.insert(names[i].into(), found);
        }
    }

    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(seat) = self.kept.remove(old) {
            self.kept.insert(new.into(), seat);
        }
    }

    /// Everybody stands up, and the next `assign` seats them in order.
    pub fn clear(&mut self) {
        self.kept.clear();
    }

    /// Forgets those that are gone.
    pub fn keep_only(&mut self, names: &[&str]) {
        self.kept.retain(|name, _| names.contains(&name.as_str()));
    }

    #[cfg(test)]
    pub fn put(&mut self, name: &str, seat: Seat) {
        self.kept.insert(name.into(), seat);
    }
}

/// Goes on to the right of the screen once it is full, so nothing ever lies on something else.
fn first_free(taken: &HashSet<Seat>, rows: i32) -> Seat {
    (0..).map(|at| (at / rows.max(1), at % rows.max(1))).find(|seat| !taken.contains(seat)).unwrap_or_default()
}

fn nearest_free(taken: &HashSet<Seat>, wanted: Seat, grid: Seat) -> Seat {
    let far = |(column, row): &Seat| (column - wanted.0).pow(2) + (row - wanted.1).pow(2);
    let all = (0..grid.0).flat_map(|column| (0..grid.1).map(move |row| (column, row)));
    all.filter(|seat| !taken.contains(seat)).min_by_key(far).unwrap_or_else(|| first_free(taken, grid.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Seat = (4, 3);

    #[test]
    fn newcomers_fill_the_gaps_and_stay_there() {
        let mut seats = Seats::default();
        assert_eq!(seats.assign(&["a", "b", "c", "d"], GRID, None), [(0, 0), (0, 1), (0, 2), (1, 0)]);
        assert_eq!(seats.assign(&["a", "c", "d"], GRID, None), [(0, 0), (0, 2), (1, 0)], "nobody moves up when one is gone");
        assert_eq!(seats.assign(&["a", "new", "c", "d"], GRID, None), [(0, 0), (0, 1), (0, 2), (1, 0)]);
    }

    #[test]
    fn what_is_dropped_sits_where_it_was_dropped() {
        let mut seats = Seats::default();
        seats.assign(&["a"], GRID, None);
        assert_eq!(seats.assign(&["a", "new"], GRID, Some((3, 2))), [(0, 0), (3, 2)]);
        let next = seats.assign(&["a", "new", "other"], GRID, Some((3, 2)))[2];
        assert!([(2, 2), (3, 1)].contains(&next), "{next:?}");
    }

    #[test]
    fn an_arrangement_from_elsewhere_is_kept() {
        let mut seats = Seats::default();
        let wanted = [("right", (9, 0)), ("bin", (0, 0)), ("crowded", (0, 0))].map(|(name, seat)| (name.to_string(), seat));
        seats.adopt(wanted.to_vec(), GRID);
        let now = seats.assign(&["bin", "crowded", "right"], GRID, None);
        assert_eq!((now[0], now[2]), ((0, 0), (3, 0)));
        assert!([(0, 1), (1, 0)].contains(&now[1]));
    }

    #[test]
    fn a_smaller_screen_changes_nothing_for_good() {
        let mut seats = Seats::default();
        seats.put("far", (9, 1));
        assert_eq!(seats.assign(&["far", "a"], GRID, None), [(0, 0), (0, 1)]);
        assert_eq!(seats.assign(&["far", "a"], (12, 3), None), [(9, 1), (0, 1)]);
    }

    #[test]
    fn more_icons_than_seats_never_lie_on_each_other() {
        let names: Vec<String> = (0..40).map(|i| i.to_string()).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut seats = Seats::default();
        let found = seats.assign(&names, GRID, Some((1, 1)));
        assert_eq!(found.iter().collect::<HashSet<_>>().len(), 40);
        seats.shift(&names, &found, &(0..40).collect(), (1, 1), GRID);
        assert_eq!(seats.kept.values().collect::<HashSet<_>>().len(), 40);
    }

    #[test]
    fn groups_move_together_and_swap_places() {
        let mut seats = Seats::default();
        let names = ["a", "b", "c"];
        let at = seats.assign(&names, GRID, None);
        seats.shift(&names, &at, &HashSet::from([0, 1]), (2, 1), GRID);
        assert_eq!(seats.assign(&names, GRID, None), [(2, 1), (2, 2), (0, 2)]);
        let at = seats.assign(&names, GRID, None);
        seats.shift(&names, &at, &HashSet::from([0, 1]), (0, 1), GRID);
        let now = seats.assign(&names, GRID, None);
        assert_eq!(now[0], (2, 2), "the seat that one of them leaves is free for the other");
        assert_eq!(now.iter().collect::<HashSet<_>>().len(), 3);
    }

    #[test]
    fn arranged_icons_have_no_seats_of_their_own() {
        let mut seats = Seats { arranged: true, ..Default::default() };
        seats.put("b", (3, 2));
        assert_eq!(seats.assign(&["a", "b"], GRID, Some((2, 2))), [(0, 0), (0, 1)]);
        seats.arranged = false;
        assert_eq!(seats.assign(&["a", "b"], GRID, None)[1], (3, 2), "and get them back");
    }

    #[test]
    fn it_survives_a_restart() {
        let mut seats = Seats { side: 96, arranged: true, shown: false, ..Default::default() };
        seats.put("My file 2.txt", (3, 1));
        seats.put("a", (0, 0));
        assert_eq!(Seats::parse(&seats.write()), seats);
        assert_eq!(Seats::parse("side 7\nseat x 1 a\nseat 1\nseat -1 2 b\nnonsense"), Seats::default());
    }

    #[test]
    fn a_new_name_keeps_the_seat() {
        let mut seats = Seats::default();
        seats.put("old", (2, 2));
        seats.rename("old", "new");
        seats.keep_only(&["new"]);
        assert_eq!(seats.assign(&["new"], GRID, None), [(2, 2)]);
    }
}
