//! Drives every screen without a window. Set DISKCANOPY_SHOTS to a folder to get pictures of them.
mod common;
use std::path::Path;

use common::*;
use diskcanopy::core::analysis::Metric;
use diskcanopy::core::snapshot;
use diskcanopy::core::text::{Unit, show};
use diskcanopy::sys;
use diskcanopy::ui::actions::Action;
use diskcanopy::ui::app::*;
use diskcanopy::ui::input::{Key, Press};
use diskcanopy::ui::overlay::Overlay;

fn demo() -> Ui {
    let mut ui = Ui::new();
    ui.demo();
    ui
}

fn dialog_text(ui: &Ui) -> String {
    let Some(Overlay::Dialog(d)) = &ui.app.overlay else { panic!("no dialog is open; toast: {:?}", toast(ui)) };
    format!("{}\n{}", d.title, d.body.join("\n"))
}

fn toast(ui: &Ui) -> String {
    ui.app.toast.as_ref().map_or(String::new(), |t| t.text.clone())
}

/// A real folder with real files: two copies of one file, a subfolder and an odd name.
fn real_folder() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let write = |name: &str, size: usize, fill: u8| {
        let p = t.path().join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![fill; size]).unwrap();
    };
    write("big.bin", 300_000, 1);
    write("copy one.bin", 200_000, 2);
    write("sub/copy two.bin", 200_000, 2);
    write("sub/deep/ملف.txt", 5_000, 3);
    write("small.txt", 10, 4);
    t
}

fn scanned(folder: &Path) -> Ui {
    let mut ui = Ui::deleting_in(Some(folder));
    ui.app.start_scan_at(folder.as_os_str());
    ui.settle();
    ui
}

fn root_path(ui: &Ui) -> Vec<u8> {
    ui.store().root().to_vec()
}

fn select(ui: &mut Ui, name: &str) {
    let path = sys::join(&root_path(ui), name.replace('/', std::str::from_utf8(&[sys::SEP]).unwrap()).as_bytes());
    ui.select_path(&path);
}

#[test]
fn every_screen_can_be_drawn() {
    let mut ui = Ui::new();
    ui.shot("start-dark");
    ui.demo();
    for (theme, dark) in [("dark", true), ("light", false)] {
        ui.app.system_dark = dark;
        ui.app.apply_theme();
        for v in View::ALL {
            ui.app.set_view(v);
            ui.settle();
            ui.shot(&format!("{v:?}-{theme}"));
        }
        ui.app.set_view(View::Chart);
        ui.settle();
        ui.click(Id::Donut(false));
        ui.shot(&format!("Bars-{theme}"));
        ui.click(Id::Donut(true));
        ui.app.set_view(View::Map);
    }
}

#[test]
fn menus_and_dialogs_can_be_drawn() {
    let mut ui = demo();
    for (id, name) in [(Id::Scan, "scan"), (Id::Unit, "unit"), (Id::Expand, "expand"), (Id::Export, "export"), (Id::More, "more")] {
        ui.click(id);
        assert!(ui.app.overlay.is_some(), "{name}");
        ui.shot(&format!("menu-{name}"));
        ui.key(Key::Esc);
        assert!(ui.app.overlay.is_none());
    }
    ui.press(Id::TreeRow(1), Press::Right);
    ui.shot("menu-item");
    ui.key(Key::Esc);
    ui.key(Key::F1);
    ui.shot("about");
    ui.key(Key::Enter);
    assert!(ui.app.overlay.is_none());
    ui.click(Id::More);
    ui.choose("Folders and files to skip");
    ui.type_text("node_modules; *.tmp");
    ui.key(Key::Enter);
    assert_eq!(ui.app.settings.excludes, ["node_modules", "*.tmp"]);
    ui.shot("skip-list");
    ui.click(Id::DialogRemove(0));
    assert_eq!(ui.app.settings.excludes, ["*.tmp"]);
}

/// Any size from tiny to huge, at any scale, must neither crash nor hang.
#[test]
fn every_size_and_scale_works() {
    let mut ui = demo();
    for (w, h, scale) in [(760, 480, 1.0), (760, 480, 2.0), (1, 1, 1.0), (300, 60, 1.0), (1920, 1080, 1.5), (3000, 300, 1.0)] {
        ui.resize(w, h, scale);
        for v in View::ALL {
            ui.app.set_view(v);
            ui.settle();
        }
        ui.app.act(Action::About);
        ui.settle();
        ui.app.close_overlay();
        ui.app.set_view(View::Map);
        ui.settle();
        ui.shot(&format!("size-{w}x{h}@{scale}"));
    }
}

/// Moves the pointer over everything in every view.
#[test]
fn hovering_never_breaks() {
    let mut ui = demo();
    for v in View::ALL {
        ui.app.set_view(v);
        ui.settle();
        for y in (0..840).step_by(37) {
            for x in (0..1320).step_by(61) {
                ui.app.mouse_move(&ui.g, x as f32, y as f32);
                if (x + y) % 5 == 0 {
                    ui.app.paint(&mut ui.g);
                }
            }
        }
    }
    ui.app.set_view(View::Map);
    ui.settle();
    ui.app.mouse_move(&ui.g, 700.0, 260.0);
    ui.settle();
    ui.shot("tip-map");
    ui.app.set_view(View::History);
    ui.settle();
    ui.app.mouse_move(&ui.g, 1000.0, 280.0);
    ui.settle();
    ui.shot("tip-history");
    ui.app.set_view(View::Chart);
    ui.settle();
    ui.app.mouse_move(&ui.g, 900.0, 330.0);
    ui.settle();
    ui.shot("tip-chart");
}

#[test]
fn the_tree_opens_and_moves_with_mouse_and_keys() {
    let mut ui = demo();
    assert_eq!(ui.selected_name(), show(&demo_root()));
    ui.click(Id::TreeRow(1));
    assert_eq!(ui.selected_name(), "Videos");
    let before = ui.app.rows.len();
    ui.key(Key::Right);
    assert!(ui.app.rows.len() > before);
    ui.key(Key::Right);
    assert_eq!(ui.selected_name(), "Holidays");
    ui.key(Key::Left);
    assert_eq!(ui.selected_name(), "Videos");
    ui.key(Key::Left);
    assert_eq!(ui.app.rows.len(), before);
    ui.key(Key::End);
    assert_eq!(ui.selected_name(), "Documents");
    ui.key(Key::Backspace);
    assert_eq!(ui.selected_name(), show(&demo_root()));
    ui.key(Key::Back);
    assert_eq!(ui.selected_name(), "Documents");
    ui.type_text("ga");
    assert_eq!(ui.selected_name(), "Games");
    ui.click(Id::Expand);
    ui.choose("Open every folder");
    assert!(ui.app.rows.len() > 26);
    ui.shot("tree-open");
    // Arabic names are found and shown like any other.
    ui.select_path(&demo_path("Documents/صور العائلة"));
    ui.app.set_view(View::Details);
    ui.settle();
    ui.shot("arabic");
    ui.click(Id::Expand);
    ui.choose("Close everything");
    assert_eq!(ui.app.rows.len(), 1);
    ui.click(Id::Expand);
    ui.choose("Open 1 level");
    assert_eq!(ui.app.rows.len(), 9);
    // Sorted by name, then turned around.
    ui.click(Id::TreeHead(Col::Name));
    let first = ui.app.rows[1].at.node;
    assert_eq!(ui.store().store().show_name(first), "Backups");
    ui.click(Id::TreeHead(Col::Name));
    let first = ui.app.rows[1].at.node;
    assert_eq!(ui.store().store().show_name(first), "Videos");
}

#[test]
fn measure_and_unit_change_the_numbers() {
    let mut ui = demo();
    ui.click(Id::Metric(Metric::Files));
    let first = ui.app.rows[1].at.node;
    assert_eq!(ui.store().store().show_name(first), "Photos");
    ui.click(Id::Unit);
    ui.choose("MB");
    assert_eq!(ui.app.unit(), Unit::MB);
    assert!(ui.app.size_text(5 << 30).starts_with("5,120"));
}

#[test]
fn lists_sort_select_and_open() {
    let mut ui = demo();
    ui.key_with(MOD, Key::Char('6'));
    assert_eq!(ui.app.view, View::Top);
    let sizes: Vec<u64> = ui.app.lines.iter().map(|l| ui.store().store().size(l.node)).collect();
    assert!(sizes.len() > 50 && sizes.is_sorted_by(|a, b| a >= b));
    ui.click(Id::TableRow(0));
    ui.key_with(SHIFT, Key::Down);
    ui.key_with(SHIFT, Key::Down);
    assert_eq!(ui.app.picked_nodes().len(), 3);
    ui.key_with(MOD, Key::Char('c'));
    assert_eq!(ui.log.lock().unwrap().clipboard.lines().count(), 3);
    ui.key(Key::End);
    assert_eq!(ui.app.focus_line, Some(ui.app.lines.len() - 1));
    assert!(ui.app.table_scroll.pos > 0.0);
    ui.key(Key::Home);
    ui.key(Key::Enter);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(ui.log.lock().unwrap().outside.len(), 1);
    // A double click in the contents goes into the folder.
    ui.app.set_view(View::Details);
    ui.settle();
    ui.press(Id::TableRow(0), Press::Twice);
    assert_eq!(ui.selected_name(), "Videos");
    // A type leads to its files.
    ui.app.set_view(View::Types);
    ui.settle();
    ui.click(Id::TableRow(0));
    ui.key(Key::Enter);
    assert_eq!(ui.app.view, View::Search);
    assert!(!ui.app.lines.is_empty() && ui.app.search.text.starts_with("ext:"));
}

#[test]
fn searching_finds_and_explains() {
    let mut ui = demo();
    ui.key_with(MOD, Key::Char('f'));
    ui.type_text("*.iso size:>1gb");
    assert_eq!(ui.app.view, View::Search);
    assert!(!ui.app.lines.is_empty());
    let scan = ui.store();
    assert!(ui.app.lines.iter().all(|l| scan.store().show_name(l.node).ends_with(".iso")));
    ui.shot("search-results");
    ui.key_with(MOD, Key::Char('a'));
    ui.type_text("رحلة");
    assert!(ui.app.lines.len() > 10);
    ui.shot("search-arabic");
    ui.key_with(MOD, Key::Char('a'));
    ui.type_text("/(/");
    assert!(!ui.app.search_error.is_empty());
    ui.shot("search-error");
    ui.key_with(MOD, Key::Char('a'));
    ui.type_text("no such thing");
    assert!(ui.app.lines.is_empty() && ui.app.search_error.is_empty());
    ui.shot("search-nothing");
    ui.key(Key::Esc);
    assert!(ui.app.search.text.is_empty());
}

#[test]
fn the_map_goes_deeper_with_a_double_click() {
    let mut ui = demo();
    ui.press(Id::Map, Press::Once);
    assert!(ui.app.map.pick.is_some());
    ui.shot("map-picked");
    ui.press(Id::Map, Press::Twice);
    assert_ne!(ui.app.sel.unwrap().node, 0);
    ui.click(Id::Up);
    assert_eq!(ui.app.sel.unwrap().node, 0);
}

#[test]
fn scrolling_dragging_and_the_divider() {
    let mut ui = demo();
    ui.app.set_view(View::Top);
    ui.settle();
    let a = ui.app.table_body;
    let (x, y) = a.center();
    ui.app.mouse_move(&ui.g, x, y);
    ui.app.wheel(x, y, -3.0);
    ui.settle();
    assert_eq!(ui.app.table_scroll.pos, 3.0 * ROW_H);
    let t = ui.app.table_track;
    ui.app.press(t.x + 5.0, t.bottom() - 2.0, Press::Once);
    ui.app.mouse_move(&ui.g, t.x + 5.0, t.bottom() + 500.0);
    ui.app.release();
    ui.settle();
    assert_eq!(ui.app.table_scroll.pos, ui.app.table_scroll.limit());
    let (x, y) = ui.place(Id::Splitter).unwrap();
    ui.app.press(x, y, Press::Once);
    ui.app.mouse_move(&ui.g, x - 100.0, y);
    ui.app.release();
    ui.settle();
    let (moved, _) = ui.place(Id::Splitter).unwrap();
    assert!((moved - (x - 100.0)).abs() < 3.0, "{x} {moved}");
}

#[test]
fn settings_are_remembered() {
    let mut ui = demo();
    ui.click(Id::Theme);
    assert!(!ui.app.theme.dark);
    ui.click(Id::Metric(Metric::Alloc));
    ui.app.save_settings();
    let s = diskcanopy::ui::settings::Settings::load(&ui.data.path().join("settings.ini"));
    assert_eq!((s.metric, s.theme), (Metric::Alloc, diskcanopy::ui::settings::ThemeChoice::Light));
}

// ---- Deleting ----------------------------------------------------------------------------------

#[test]
fn deleting_asks_first_and_cancel_keeps_everything() {
    let folder = real_folder();
    let mut ui = scanned(folder.path());
    let bytes = ui.store().store().size(0);
    assert_eq!(bytes, 705_010);
    select(&mut ui, "big.bin");
    ui.app.tree_focus = true;
    ui.key(Key::Delete);
    let text = dialog_text(&ui);
    assert!(text.contains("big.bin") && text.contains(sys::TRASH), "{text}");
    ui.shot("delete");
    ui.key(Key::Esc);
    assert!(ui.log.lock().unwrap().removed.is_empty());
    // The safe button is the chosen one when it cannot be undone.
    ui.key_with(SHIFT, Key::Delete);
    assert!(dialog_text(&ui).contains("cannot be undone"));
    ui.shot("delete-for-good");
    ui.key(Key::Enter);
    assert!(ui.log.lock().unwrap().removed.is_empty());
    assert!(folder.path().join("big.bin").exists());
    // Yes deletes this file and nothing else, and the numbers follow.
    ui.key(Key::Delete);
    ui.click(Id::DialogButton(0));
    let log = ui.log.lock().unwrap().removed.clone();
    assert_eq!(log.len(), 1);
    assert_eq!((log[0].0.len(), log[0].1), (1, false));
    assert!(show(&log[0].0[0]).ends_with("big.bin"));
    assert!(!folder.path().join("big.bin").exists() && folder.path().join("small.txt").exists());
    assert_eq!(ui.store().store().size(0), 405_010);
    assert_eq!(ui.selected_name(), show(ui.store().store().name(0)));
}

#[test]
fn a_folder_and_things_inside_it_are_deleted_once() {
    let folder = real_folder();
    let mut ui = scanned(folder.path());
    let (scan, root) = (ui.store(), root_path(&ui));
    let find = |name: &str| {
        scan.store().find_path(&sys::join(&root, name.replace('/', std::str::from_utf8(&[sys::SEP]).unwrap()).as_bytes())).unwrap()
    };
    let nodes = vec![find("sub/copy two.bin"), find("sub"), find("sub/deep")];
    let r = diskcanopy::ui::actions::Removal { scan: ui.app.sel.unwrap().scan, nodes, permanent: false };
    ui.app.act(Action::Remove(r));
    ui.settle();
    ui.click(Id::DialogButton(0));
    assert_eq!(ui.log.lock().unwrap().removed[0].0.len(), 1);
    assert!(!folder.path().join("sub").exists());
    assert_eq!(ui.store().store().files(0), 3);
}

#[test]
fn a_file_replaced_by_nothing_is_not_deleted_blindly() {
    let folder = real_folder();
    let mut ui = scanned(folder.path());
    select(&mut ui, "sub/copy two.bin");
    ui.app.tree_focus = true;
    ui.key(Key::Delete);
    std::fs::remove_dir_all(folder.path().join("sub")).unwrap();
    ui.click(Id::DialogButton(0));
    assert!(ui.log.lock().unwrap().removed.is_empty());
    assert!(toast(&ui).contains("cannot be found"), "{}", toast(&ui));
}

#[test]
fn important_places_and_saved_scans_cannot_be_deleted() {
    let folder = real_folder();
    let mut ui = scanned(folder.path());
    let id = ui.app.sel.unwrap().scan;
    // The scanned folder itself.
    ui.app.act(Action::Remove(diskcanopy::ui::actions::Removal { scan: id, nodes: vec![0], permanent: true }));
    assert!(ui.app.overlay.is_none());
    // A made-up scan of the real system folder.
    let system: &[&[u8]] = if cfg!(windows) { &[b"C:\\", b"Windows"] } else { &[b"/", b"usr"] };
    let scan = diskcanopy::core::scan::Scan::new(system[0], Default::default());
    let node = diskcanopy::core::store::NewNode {
        name_len: system[1].len() as u16,
        flags: diskcanopy::core::store::flag::DIR,
        ..Default::default()
    };
    let n = scan.store().add(0, &[node], system[1].into()).unwrap();
    scan.mark_loaded("test", 1, 1);
    let id = ui.app.add_scan(scan.clone(), false);
    ui.app.act(Action::Remove(diskcanopy::ui::actions::Removal { scan: id, nodes: vec![n], permanent: true }));
    assert!(ui.app.overlay.is_none());
    assert!(toast(&ui).contains("belongs to the system"), "{}", toast(&ui));
    // A saved scan is only a picture: nothing on the disk is touched through it.
    let file = folder.path().join("old.dcscan");
    let real = ui.app.scans[0].scan.clone();
    snapshot::save(&real, &file).unwrap();
    ui.app.open_saved(file);
    ui.settle();
    select(&mut ui, "big.bin");
    ui.app.tree_focus = true;
    ui.key(Key::Delete);
    assert!(ui.app.overlay.is_none() && toast(&ui).contains("saved scan"), "{}", toast(&ui));
    ui.key(Key::Enter);
    ui.app.set_view(View::Owners);
    ui.settle();
    ui.click(Id::OwnersStart);
    ui.app.set_view(View::Dupes);
    ui.settle();
    ui.click(Id::DupStart);
    assert!(ui.app.owners.is_empty() && ui.app.dupes.is_empty());
    let log = ui.log.lock().unwrap();
    assert!(log.outside.is_empty() && log.removed.is_empty());
}

#[test]
fn duplicates_are_found_and_only_the_ticked_copy_goes() {
    let folder = real_folder();
    let mut ui = scanned(folder.path());
    ui.app.set_view(View::Dupes);
    ui.settle();
    ui.click(Id::DupMin);
    ui.choose("Any size");
    ui.click(Id::DupStart);
    assert_eq!(ui.app.dupes.len(), 1);
    assert_eq!(ui.app.lines.len(), 3);
    ui.click(Id::TableCheck(1));
    ui.click(Id::TableCheck(2));
    ui.click(Id::DeletePicked);
    assert!(dialog_text(&ui).contains("every copy"));
    ui.shot("dupes-careful");
    ui.key(Key::Esc);
    ui.click(Id::DupSelect);
    ui.choose("Extra copies, keep the newest");
    assert_eq!(ui.app.picked.len(), 1);
    ui.shot("dupes");
    ui.click(Id::DeletePicked);
    assert!(!dialog_text(&ui).contains("every copy"));
    ui.click(Id::DialogButton(0));
    let left = [folder.path().join("copy one.bin"), folder.path().join("sub/copy two.bin")];
    assert_eq!(left.iter().filter(|p| p.exists()).count(), 1);
}

// ---- Files -------------------------------------------------------------------------------------

#[test]
fn saving_comparing_and_exporting() {
    let folder = real_folder();
    let out = tempfile::tempdir().unwrap();
    let mut ui = scanned(folder.path());
    let file = out.path().join("before.dcscan");
    ui.log.lock().unwrap().answer = Some(file.clone());
    ui.key_with(MOD, Key::Char('s'));
    assert!(file.exists() && toast(&ui).contains("saved"));
    std::fs::write(folder.path().join("sub/new.bin"), vec![9; 100_000]).unwrap();
    ui.key(Key::F5);
    assert_eq!(ui.store().store().size(0), 805_010);
    ui.click(Id::More);
    ui.log.lock().unwrap().answer = Some(file.clone());
    ui.choose("Compare with a saved scan");
    assert!(ui.app.compare.is_some(), "{}", toast(&ui));
    ui.shot("compare");
    let node = ui.store().store().find_path(&sys::join(&root_path(&ui), b"sub")).unwrap();
    let cell = ui.app.change_cell(node);
    assert!(cell.change > 0 && cell.text.starts_with('+'), "{}", cell.text);
    ui.click(Id::StopCompare);
    assert!(ui.app.compare.is_none());
    for ending in ["csv", "html", "txt", "xml"] {
        let file = out.path().join(format!("report.{ending}"));
        ui.log.lock().unwrap().answer = Some(file.clone());
        ui.click(Id::Export);
        ui.choose("Folders and files");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("new.bin") && text.contains("ملف.txt"), "{ending}");
    }
    ui.app.set_view(View::Top);
    ui.settle();
    ui.click(Id::Export);
    ui.choose("Copy the list");
    assert!(ui.log.lock().unwrap().clipboard.contains("big.bin"));
}

#[test]
fn broken_and_missing_input_gives_a_message() {
    let t = tempfile::tempdir().unwrap();
    let bad = t.path().join("bad.dcscan");
    std::fs::write(&bad, b"not a scan at all").unwrap();
    let mut ui = Ui::new();
    ui.app.drop_path(bad);
    ui.settle();
    assert!(ui.app.scans.is_empty() && !toast(&ui).is_empty());
    ui.shot("toast");
    ui.app.start_scan_at(t.path().join("missing").as_os_str());
    ui.settle();
    ui.app.drop_path(t.path().join("bad.dcscan"));
    ui.settle();
    ui.shot("missing");
}

#[test]
fn stopping_and_closing_while_scanning() {
    let mut ui = Ui::new();
    let home = std::env::var_os(if cfg!(windows) { "ProgramFiles" } else { "HOME" }).unwrap();
    ui.app.start_scan_at(&home);
    ui.app.pump();
    ui.app.paint(&mut ui.g);
    ui.shot("scanning");
    ui.app.key(Key::Esc);
    ui.settle();
    let id = ui.app.scans[0].id;
    ui.app.start_scan_at(&home);
    ui.app.close_scan(id);
    ui.app.shut_down();
    ui.settle();
}

/// Not a check but a measurement, on a real folder:
/// `DISKCANOPY_ROOT=C:\ cargo test --release --test ui -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn frame_times() {
    let Some(root) = std::env::var_os("DISKCANOPY_ROOT") else { return };
    let mut ui = Ui::new();
    ui.app.start_scan_at(&root);
    ui.settle();
    println!("{} entries", ui.store().store().count());
    let mut first = true;
    for v in View::ALL {
        ui.app.set_view(v);
        ui.settle();
        let mut times: Vec<f64> = (0..60)
            .map(|i| {
                if i % 2 == 0 {
                    ui.app.tree_scroll.by(ROW_H);
                    ui.app.table_scroll.by(ROW_H);
                }
                let t = std::time::Instant::now();
                ui.app.paint(&mut ui.g);
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("{v:?}: half of the frames under {:.1} ms, slowest {:.1} ms", times[30], times[59]);
        if std::mem::take(&mut first) {
            ui.click(Id::Expand);
            ui.choose("Open 2 levels");
        }
    }
}

/// Makes the pictures for the README from the made-up drive:
/// `DISKCANOPY_SHOTS=folder cargo test --test ui -- --ignored readme_pictures`
#[test]
#[ignore = "makes pictures"]
fn readme_pictures() {
    let mut ui = demo();
    ui.resize(1320, 840, 1.5);
    ui.app.system_dark = true;
    for (view, name) in [(View::Map, "dark"), (View::Chart, "chart"), (View::Types, "types"), (View::History, "history")] {
        ui.app.set_view(view);
        ui.settle();
        ui.shot(&format!("screenshot-{name}"));
    }
    ui.app.system_dark = false;
    ui.app.apply_theme();
    ui.app.set_view(View::Map);
    ui.settle();
    ui.shot("screenshot-light");

    // The scenes of the short film, one picture each.
    let mut ui = demo();
    ui.resize(1100, 700, 1.0);
    ui.shot("film-1");
    let a = ui.app.map.area;
    ui.app.mouse_move(&ui.g, a.x + 40.0, a.y + 70.0);
    ui.settle();
    ui.shot("film-2");
    ui.app.mouse_leave();
    ui.click(Id::TreeRow(1));
    ui.key(Key::Right);
    ui.app.mouse_leave();
    ui.settle();
    ui.shot("film-3");
    ui.key(Key::Home);
    ui.app.set_view(View::Chart);
    ui.app.mouse_leave();
    ui.settle();
    ui.shot("film-4");
    ui.app.set_view(View::Top);
    ui.settle();
    ui.shot("film-5");
    ui.key_with(MOD, Key::Char('f'));
    for (i, part) in ["size:", ">1gb ", "older:1y"].into_iter().enumerate() {
        ui.type_text(part);
        ui.shot(&format!("film-{}", 6 + i));
    }
    ui.key(Key::Esc);
    ui.app.set_view(View::History);
    ui.settle();
    ui.shot("film-9");
}
