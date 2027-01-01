//! What was found in a file, and how bad it is.

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Verdict {
    Fine,
    /// Worth telling, but nothing to act on.
    Odd,
    Bad,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Reason {
    pub points: u32,
    pub text: String,
    /// From a rule that somebody wrote for one known kind of malware, not from our own suspicion.
    pub is_known: bool,
}

#[derive(Default, Debug)]
pub struct Report {
    pub reasons: Vec<Reason>,
    /// Title and value, for whoever wants to know more.
    pub facts: Vec<(&'static str, String)>,
    /// Whose signature it carries, if that one holds.
    pub signer: Option<String>,
    /// Whether anybody wants to read the facts. Some take longer than everything else.
    pub is_long: bool,
}

const BAD: u32 = 70;
const ODD: u32 = 35;

impl Report {
    pub fn suspect(&mut self, points: u32, text: impl Into<String>) {
        self.add(Reason { points, text: text.into(), is_known: false });
    }

    pub fn recognise(&mut self, points: u32, text: impl Into<String>) {
        self.add(Reason { points, text: text.into(), is_known: true });
    }

    pub fn add(&mut self, reason: Reason) {
        match self.reasons.iter_mut().find(|known| known.text == reason.text) {
            Some(known) => known.points = known.points.max(reason.points),
            None => self.reasons.push(reason),
        }
    }

    /// For a place where only administrators can put something.
    pub fn calm(&mut self) {
        self.reasons.iter_mut().filter(|reason| !reason.is_known).for_each(|reason| reason.points /= 2);
    }

    pub fn fact(&mut self, title: &'static str, value: impl Into<String>) {
        let value = value.into();
        if !value.trim().is_empty() {
            self.facts.push((title, value));
        }
    }

    /// The worst counts in full and everything else by half. A signature that holds speaks for whoever made it:
    /// suspicion alone does not count then, and one rule alone is not enough, because rules can be wrong.
    pub fn points(&self) -> u32 {
        let mut points: Vec<u32> = self.reasons.iter().filter(|reason| self.signer.is_none() || reason.is_known).map(|reason| reason.points).collect();
        points.sort_unstable_by(|a, b| b.cmp(a));
        let sum = points.first().unwrap_or(&0) + points.iter().skip(1).sum::<u32>() / 2;
        let most = if self.signer.is_some() && points.len() < 2 { BAD - 1 } else { 100 };
        sum.min(most)
    }

    pub fn verdict(&self) -> Verdict {
        match self.points() {
            BAD.. => Verdict::Bad,
            ODD.. => Verdict::Odd,
            _ => Verdict::Fine,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suspicion_adds_up() {
        let mut report = Report::default();
        report.suspect(30, "a");
        assert_eq!(report.verdict(), Verdict::Fine);
        report.suspect(20, "b");
        assert_eq!((report.points(), report.verdict()), (40, Verdict::Odd));
        report.suspect(30, "a");
        assert_eq!(report.points(), 40, "the same thing counts once");
        report.suspect(50, "c");
        assert_eq!(report.verdict(), Verdict::Bad);
    }

    #[test]
    fn a_signature_outweighs_suspicion_but_not_two_rules() {
        let mut report = Report { signer: Some("Somebody".into()), ..Report::default() };
        report.suspect(90, "looks odd");
        assert_eq!(report.verdict(), Verdict::Fine);
        report.recognise(80, "one rule");
        assert_eq!(report.verdict(), Verdict::Odd);
        report.recognise(75, "another");
        assert_eq!(report.verdict(), Verdict::Bad);
    }
}
