//! Backup of the board settings: a text file with one `$n=value` per line, the same as grblHAL prints for `$$`.

use crate::grbl::setting_info;
use std::collections::BTreeMap;

pub type Values = BTreeMap<u32, String>;

const TITLE: &str = "# Steel's Plazma ST-S board settings";

/// A setting whose value in the file differs from the one on the board.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub key: u32,
    pub now: String,
    pub new: String,
}

impl Change {
    /// `$100 X steps`
    pub fn name(&self) -> String {
        format!("${} {}", self.key, setting_info(self.key).unwrap_or_default().0).trim().into()
    }
}

pub fn file_name(date: &str) -> String {
    format!("sts17-settings-{date}.txt")
}

pub fn to_text(board: &str, date: &str, values: &Values) -> String {
    let mut s = format!("{TITLE}\n# {board}, {date}\n");
    values.iter().for_each(|(k, v)| s.push_str(&format!("${k}={v}\n")));
    s
}

/// None if the file is something else, so that every file can be tried.
pub fn parse(text: &str) -> Option<Values> {
    let mut values = Values::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let (k, v) = line.strip_prefix('$')?.split_once('=')?;
        values.insert(k.parse().ok()?, v.trim().to_string());
    }
    (!values.is_empty()).then_some(values)
}

/// The same number however it is written: `4400`, `4400.000` or, typed by hand, `4400,0`. The board keeps 32 bit numbers: `273.925` comes back as `273.92501`.
pub fn same(a: &str, b: &str) -> bool {
    let number = |s: &str| s.trim().replace(',', ".").parse::<f64>();
    match (number(a), number(b)) {
        (Ok(a), Ok(b)) => (a - b).abs() < 2e-5 + a.abs() * 1e-6,
        _ => a.trim() == b.trim(),
    }
}

/// What has to be written so that the board matches the file. Settings that the board does not have are left out.
/// Homing ($22) comes first: the board refuses soft limits ($20) while homing is off.
pub fn changes(board: &Values, file: &Values) -> Vec<Change> {
    let mut v: Vec<Change> = file
        .iter()
        .filter_map(|(k, new)| {
            let now = board.get(k)?;
            (!same(now, new)).then(|| Change { key: *k, now: now.clone(), new: new.clone() })
        })
        .collect();
    v.sort_by_key(|c| (c.key != 22, c.key));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(v: &[(u32, &str)]) -> Values {
        v.iter().map(|(k, v)| (*k, v.to_string())).collect()
    }

    #[test]
    fn a_backup_reads_back_the_same() {
        let v = values(&[(20, "1"), (100, "271.186"), (300, "sts17")]);
        assert_eq!(parse(&to_text("STS17", "2026-12-23", &v)), Some(v));
    }

    #[test]
    fn a_cutting_file_is_not_a_backup() {
        assert_eq!(parse("G21\nG90\nM3\n"), None);
        assert_eq!(parse("$100=5\nG0 X1\n"), None);
        assert_eq!(parse("# only a comment\n"), None);
    }

    #[test]
    fn only_real_differences_are_written_and_homing_comes_first() {
        let board = values(&[(20, "0"), (22, "0"), (100, "250.000"), (101, "273.92501"), (110, "5000")]);
        let file = values(&[(20, "1"), (22, "1"), (100, "250"), (101, "273.925"), (110, "6000"), (999, "1")]);
        assert_eq!(changes(&board, &file).iter().map(|c| c.key).collect::<Vec<_>>(), [22, 20, 110]);
    }
}
