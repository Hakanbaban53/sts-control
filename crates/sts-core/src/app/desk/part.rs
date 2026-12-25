//! The open file: how the part lies on the sheet, and everything computed from it.

use super::{Desk, Opened, file_name};
use crate::backup;
use crate::estimate::estimate;
use crate::job::{self, CutIndex, CutValues, Plate, Transform};
use crate::journal::fnv64;
use crate::rules::Act;
use crate::shop::{CutRow, find_row};
use crate::{ExportOptions, MarkMode, Stats, export, t};

impl Desk {
    pub fn opts(&self) -> ExportOptions {
        ExportOptions { pierce_s: self.set.pierce_s, default_feed: self.set.feed, mark: if self.set.mark_cut { MarkMode::Cut } else { MarkMode::Skip }, return_home: false, dry_run: false }
    }

    /// Opens a cutting file. Something else (a drawing, a photo) is refused and the file that was open stays.
    pub fn load(&mut self, name: &str, bytes: &[u8]) -> bool {
        let p = crate::load(name, bytes);
        log::info!(target: "app", "file {name}: {} bytes, {:?}, {:?}, warnings {:?}", bytes.len(), p.format, p.stats(), p.warnings);
        if p.stats().moves == 0 {
            self.set.recent.retain(|r| file_name(r) != name);
            self.fail(t!("No cutting path in {}. ESSI (MPG) and G-code files can be opened.", name));
            return false;
        }
        let path = self.set.recent.first().filter(|r| file_name(r) == name).cloned().unwrap_or_else(|| name.to_string());
        self.source = Some((path, fnv64(bytes)));
        if self.set.auto_chart
            && let Some(s) = &p.sheet
            && let Some(i) = find_row(&self.set.chart, s.material.as_deref(), s.thickness)
        {
            let r = self.use_row(i);
            self.ok(t!("Cut chart: {} {} mm → {:.0} mm/min, {:.1} s pierce", r.material, r.thickness, r.feed, r.pierce_s));
        }
        self.base = Some(p);
        self.from_sd = false;
        self.part_t = Transform::default();
        self.trail.clear();
        self.resume = None;
        // A question on screen was about the file that was open before
        self.confirm_start = false;
        self.confirm = None;
        self.rebuild();
        self.opened = Some(Opened::Job);
        if let Some(c) = self.ctl.as_mut() {
            c.note(t!("File opened: {}", name));
        }
        true
    }

    /// Uses the speed and pierce delay of a row in the cutting table.
    pub fn use_row(&mut self, i: usize) -> CutRow {
        let r = self.set.chart[i].clone();
        self.set.feed = r.feed;
        self.set.pierce_s = r.pierce_s;
        r
    }

    /// The plate that turns the path. A file read from the card already has its placement applied.
    pub fn active_plate(&self) -> Option<&Plate> {
        self.plate.as_ref().filter(|_| !self.from_sd)
    }

    /// When a setting, the placement or the plate changes, G-code, time and checks are computed again.
    pub fn rebuild(&mut self) {
        let opts = self.opts();
        // A file read from the card is the same as the one on the card until its placement changes
        if !(self.from_sd && self.part_t.is_identity()) {
            self.sd_match = None;
        }
        self.upload_is_current = false;
        let Some(base) = &self.base else {
            self.placed = None;
            self.program = None;
            self.paths.clear();
            self.lines.clear();
            self.issues.clear();
            self.cut_ix = CutIndex::default();
            self.stats = Stats::default();
            self.values = None;
            self.part_bounds = None;
            self.bounds = None;
            return;
        };
        let placed = base.transformed(&self.part_t);
        let program = match self.active_plate() {
            Some(pl) => placed.transformed(&pl.transform()),
            None => placed.clone(),
        };
        self.paths = program.paths(0.01);
        self.lines = export::to_grbl(&program, &opts);
        self.limits = self.machine_limits();
        self.est = Some(estimate(&program, &opts, &self.limits.1));
        self.issues = job::check(&placed, self.active_plate(), &opts, &self.limits.0);
        self.stats = program.stats();
        self.values = CutValues::new(&program, &opts);
        self.part_bounds = placed.bounds();
        self.bounds = program.bounds();
        self.cut_ix = CutIndex::new(&program, self.set.mark_cut);
        self.placed = Some(placed);
        self.program = Some(program);
    }

    pub fn apply_plate(&mut self) {
        self.plate_err = None;
        self.plate = match self.plate_pts.len() {
            0 | 1 => None,
            _ => match Plate::from_points(&self.plate_pts) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.plate_err = Some(e);
                    None
                }
            },
        };
        self.rebuild();
        self.refit = true;
    }

    /// Adds the current torch position as a corner of the sheet. If it is next to a corner already taken, corrects that one.
    /// Only while the torch stands still: the position of a moving one is already old when it arrives.
    pub fn plate_point(&mut self) {
        if self.refused(Act::Move) {
            return;
        }
        let Some(p) = self.tool_pos() else { return };
        let i = match self.plate_pts.iter().position(|q| q.dist(p) < job::MIN_EDGE) {
            Some(i) => {
                self.plate_pts[i] = p;
                i
            }
            None if self.plate_pts.len() < 4 => {
                self.plate_pts.push(p);
                self.plate_pts.len() - 1
            }
            None => return self.warn(t!("At most four corners can be taken.")),
        };
        self.plate_retaken = self.pending.is_some() || self.zero_lost;
        if let Some(c) = self.ctl.as_mut() {
            c.note(t!("Plate point {}: X {:.2} Y {:.2}", i + 1, p.x, p.y));
        }
        self.apply_plate();
    }

    pub fn plate_remove(&mut self, i: usize) {
        if i < self.plate_pts.len() {
            self.plate_pts.remove(i);
            self.apply_plate();
        }
    }

    pub fn plate_reset(&mut self) {
        self.plate_pts.clear();
        self.plate_retaken = false;
        self.apply_plate();
    }

    fn remember(&mut self, path: &str) {
        self.set.recent.retain(|p| p != path);
        self.set.recent.insert(0, path.to_string());
        self.set.recent.truncate(6);
    }

    /// A cutting file, an update package or (on a computer) a firmware file.
    pub fn open_bytes(&mut self, name: String, bytes: Vec<u8>) {
        if self.refused(Act::Plan) {
            return;
        }
        if name.to_ascii_lowercase().ends_with(".sts") {
            self.opened = Some(Opened::Package);
            if !self.refused(Act::Package)
                && let Some(c) = self.ctl.as_mut()
            {
                c.send_package(bytes);
            }
            return;
        }
        if name.to_ascii_lowercase().ends_with(".uf2") {
            match crate::flash::Firmware::load(name, bytes) {
                Ok(fw) => {
                    self.firmware = Some(fw);
                    self.flasher = Default::default();
                    self.opened = Some(Opened::Package);
                }
                Err(e) => self.fail(e),
            }
            return;
        }
        if let Some(file) = std::str::from_utf8(&bytes).ok().and_then(backup::parse) {
            return self.open_backup(&file);
        }
        self.load(&name, &bytes);
    }

    pub fn open_path(&mut self, path: &str) {
        match std::fs::read(path) {
            Ok(b) => {
                let name = file_name(path);
                let cut = ![".sts", ".uf2"].iter().any(|e| name.to_ascii_lowercase().ends_with(e)) && std::str::from_utf8(&b).ok().and_then(backup::parse).is_none();
                if cut {
                    self.remember(path);
                }
                self.open_bytes(name, b);
            }
            Err(e) => {
                self.set.recent.retain(|p| p != path);
                self.fail(t!("Could not open: {}", e));
            }
        }
    }
}
