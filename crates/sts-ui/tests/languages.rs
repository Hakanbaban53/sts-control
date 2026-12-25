//! In every language and at every size: STOP is visible, no button sticks out of the screen, nothing is drawn over a text, and no Turkish is left
//! in the others.
//! The language is one for the whole process, so this is a separate test file with a single test.

mod drawn;

use drawn::drawn_over;
use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use sts_core::settings::Settings;
use sts_core::updater::{Fault, How, Newer, Source, Version};
use sts_core::{Lang, t};
use sts_ui::app::StsApp;

const MPG: &[u8] = include_bytes!("../../sts-core/tests/fixtures/feed-bevel.mpg");

#[test]
fn every_language_fits_and_is_complete() {
    sts_core::DATA_DIR.get_or_init(|| std::env::temp_dir().join(format!("sts-lang-data-{}", std::process::id())));
    for (lang, stop) in [(Lang::En, "STOP"), (Lang::De, "STOPP"), (Lang::Tr, "DURDUR")] {
        for size in [(320.0, 2800.0), (360.0, 2800.0), (360.0, 640.0), (640.0, 360.0), (390.0, 844.0), (1000.0, 1000.0), (1280.0, 720.0), (1440.0, 900.0)] {
            for args in [
                &["--panel=job"][..],
                &["--panel=sd"],
                &["--panel=plate"],
                &["--panel=console"],
                &["--demo-cut"],
                &["--page=settings"],
                &["--page=system"],
                &["--page=settings", "open"],
                &["--page=system", "open"],
                &["--page=system", "new version"],
                &["--page=settings", "locked"],
                &["--page=system", "locked"],
                &["--dialog=start"],
                &["--dialog=resume"],
                &["--dialog=connect"],
                &["--dialog=files", "no files"],
                &["--demo-estop"],
                &["--demo-lost"],
            ] {
                let mut a = StsApp::with_settings(Settings { lang, device_name: "PC".into(), ..Settings::default() });
                a.desk.pending = None;
                a.desk.events = Default::default(); // no lines from an earlier run
                a.arg("--demo");
                a.desk.load("feed-bevel.mpg", MPG);
                for x in args {
                    match *x {
                        // Every list open, a value typed in every field, a row in the chart
                        "open" => {
                            a.desk.edits = (0..500).map(|k| (k, "12345.678".into())).collect();
                            a.desk.set.chart.push(Default::default());
                        }
                        // As on Android before the access to files is allowed
                        "no files" => {
                            a.desk.files.access = || false;
                            a.desk.files.cd("/storage/emulated/0/Download".into());
                        }
                        "new version" => {
                            let version: Version = "9.0.0-beta.1".parse().unwrap();
                            a.desk.set.look_for_versions = false; // nothing goes over the network here
                            a.desk.watch_versions(Some(Source { url: "http://127.0.0.1:9".into(), keys: vec![], version: version.clone() }), Some(How::Deb));
                            let why = t!("This version has no package for this device ({}).", "deb-x64");
                            a.desk.updater.newer =
                                Some(Newer { version, notes: "New".into(), page: "https://github.com/Hakanbaban53/sts-plazma/releases/tag/v9.0.0".into(), file: Err(why), how: None });
                            a.desk.updater.fault = Some(Fault::Loud(t!("The folder of the app cannot be written to ({}). Move the file to a folder of your own.", "Permission denied")));
                        }
                        "locked" => {
                            a.desk.set_pin("2468");
                            a.desk.lock_now();
                        }
                        x => a.arg(x),
                    }
                }
                let mut h = Harness::builder().with_size(vec2(size.0, size.1)).build_ui_state(|ui, app: &mut StsApp| app.frame(ui), a);
                h.run_steps(30);
                if args[0] == "--demo-cut" {
                    let mut cuts = |_| {
                        h.run_steps(1);
                        h.state().desk.cutting()
                    };
                    assert!((0..600).any(&mut cuts), "the cut did not start");
                }
                if args.contains(&"open") {
                    let name = if args[0] == "--page=settings" { t!("Signal and motor settings ({})", "").replace("()", "") } else { t!("Pins").into() };
                    h.get_all_by_label_contains(&name).last().unwrap().click();
                    h.run_steps(20);
                }
                if !args[0].starts_with("--dialog") {
                    let over = drawn_over(h.output());
                    assert!(over.is_empty(), "{lang:?} {size:?} {args:?}: {over:#?}");
                }
                let mut seen = Vec::new();
                let mut todo: Vec<_> = h.root().children().collect();
                while let Some(n) = todo.pop() {
                    let a = n.accesskit_node();
                    if matches!(a.role(), Role::Button | Role::CheckBox | Role::Switch | Role::TextInput | Role::SpinButton | Role::Slider) {
                        let r = n.rect();
                        assert!(r.left() > -1.0 && r.right() < size.0 + 1.0, "{lang:?} {size:?} {args:?}: {:?} sticks out, {r:?}", a.label());
                    }
                    seen.extend([a.label(), a.value()].into_iter().flatten());
                    todo.extend(n.children());
                }
                let turkish: Vec<_> = seen.iter().filter(|s| s.contains(['ı', 'ğ', 'ş', 'İ', 'ç']) && *s != "Türkçe").collect();
                assert!(lang == Lang::Tr || turkish.is_empty(), "{lang:?} {size:?} {args:?}: {turkish:#?}");
                assert!(seen.iter().any(|s| s == stop) || args[0].starts_with("--page"), "{lang:?} {size:?} {args:?}: no {stop}");
            }
        }
    }
}
