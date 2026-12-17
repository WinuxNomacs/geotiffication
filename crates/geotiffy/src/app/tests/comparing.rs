//! Two layers beside each other: the line, the bar, the colours, and the picture of it.

use super::super::comparing::Shows;
use super::*;

/// `old` goes from 100 to 109 and `new`, the upper layer, from 150 to 159, with the first as the left one.
fn compare_two() -> (TempDir, Window) {
    let folder = tempfile::tempdir().unwrap();
    let files = [("old.tif", 100), ("new.tif", 150)].map(|(name, lowest)| {
        let path = folder.path().join(name);
        let size = (40, 30, 1);
        test_files::write_bytes(&path, size, (500_000.0, 4_983_000.0), 10.0, |x, _, _| {
            lowest + (x % 10) as u8
        });
        path
    });
    let mut window = open(&[&files[0], &files[1]]);
    start(&mut window, "old", "new");
    (folder, window)
}

fn start(window: &mut Window, left: &str, right: &str) {
    click(window, &format!("More for {left}"));
    click(window, "Compare with");
    let entries = window.query_all_by_role_and_label(egui::Role::Button, right);
    entries.last().unwrap().click();
    window.run_steps(4);
    wait(window, "both layers", is_quiet);
}

fn shows(window: &mut Window) -> Option<Shows> {
    app(window).comparing.as_ref().map(|it| it.shows)
}

/// The parts of the window that tiles are drawn in.
fn drawn_in(window: &mut Window) -> Vec<Rect> {
    window.step();
    let tiles = window.output().shapes.iter().filter(|clipped| {
        let texture = clipped.shape.texture_id();
        texture != egui::TextureId::default() && clipped.clip_rect.is_positive()
    });
    let mut places: Vec<Rect> = tiles.map(|clipped| clipped.clip_rect).collect();
    places.dedup();
    places
}

/// What "Save picture" writes, as its width and the red of each pixel.
fn picture(window: &mut Window, folder: &TempDir) -> (usize, Vec<f64>) {
    let file = folder.path().join("map.png");
    let order = app(window).order(1.0).unwrap();
    saving::save(&order, &file, true).unwrap();
    (order.width, stored(&file))
}

#[test]
fn each_layer_is_seen_on_its_side_of_the_line_and_also_in_a_saved_picture() {
    let (folder, mut window) = compare_two();
    let canvas = app(&mut window).canvas;
    let (left, right) = canvas.split_left_right_at_x(canvas.center().x);
    // From the bottom up.
    assert_eq!(drawn_in(&mut window), [left, right]);
    let (width, both) = picture(&mut window, &folder);

    click(&mut window, "Only old");
    assert_eq!(drawn_in(&mut window), [canvas]);
    let (_, old) = picture(&mut window, &folder);
    click(&mut window, "Only new");
    let (_, new) = picture(&mut window, &folder);
    // In their own colours both look the same but for the direction, so one gets another ramp.
    let layer = app(&mut window).map.layers()[0].id();
    let mut turned = app(&mut window).style(layer).unwrap().clone();
    if let Colours::Ramp { is_reversed, .. } = &mut turned.colours {
        *is_reversed = true;
    }
    app(&mut window).change_style(layer, turned);
    wait(&mut window, "the other ramp", is_quiet);
    let (_, turned) = picture(&mut window, &folder);
    assert!(new == old && turned != new);
    click(&mut window, "Both");
    let (_, mixed) = picture(&mut window, &folder);
    assert_eq!(both.len(), mixed.len());
    let middle = width / 2;
    for (index, value) in mixed.iter().enumerate() {
        let column = index % width;
        let expected = match column {
            _ if column + 3 < middle => old[index],
            _ if column > middle + 3 => turned[index],
            _ => continue,
        };
        assert_eq!(*value, expected, "{index}");
    }
    // The line itself, with its rim.
    let row = mixed.len() / 2 / width * width;
    assert!(
        mixed[row + middle - 3..row + middle + 3]
            .windows(4)
            .any(|it| it == [0.0, 255.0, 255.0, 0.0])
    );

    click(&mut window, "Level line");
    let (above, below) = canvas.split_top_bottom_at_y(canvas.center().y);
    assert_eq!(drawn_in(&mut window), [above, below]);
    click(&mut window, "Swap");
    assert_eq!(drawn_in(&mut window), [below, above]);
}

#[test]
fn the_line_is_dragged_and_the_map_stays_where_it_is() {
    let (_folder, mut window) = compare_two();
    let canvas = app(&mut window).canvas;
    let view = app(&mut window).view;
    let drag = |window: &mut Window, from: egui::Pos2, to: egui::Pos2| {
        window.hover_at(from);
        window.step();
        window.drag_at(from);
        window.step();
        window.hover_at(to);
        window.step();
        window.drop_at(to);
        window.run_steps(2);
    };
    // Not by its grip.
    let from = canvas.center() + vec2(0.0, 150.0);
    drag(&mut window, from, from + vec2(120.0, 10.0));
    let (left, right) = canvas.split_left_right_at_x(canvas.center().x + 120.0);
    assert_eq!(drawn_in(&mut window), [left, right]);
    assert_eq!(app(&mut window).view, view);
    // Elsewhere the map is dragged as ever.
    drag(
        &mut window,
        canvas.center(),
        canvas.center() + vec2(30.0, 0.0),
    );
    assert_ne!(app(&mut window).view, view);
    assert_eq!(drawn_in(&mut window), [left, right]);
}

#[test]
fn the_space_bar_shows_one_layer_after_the_other_but_not_while_it_is_held_down() {
    let (_folder, mut window) = compare_two();
    let space = |window: &mut Window, pressed: bool, repeat: bool| {
        window.event(egui::Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed,
            repeat,
            modifiers: Modifiers::NONE,
        });
        window.run_steps(2);
    };
    space(&mut window, true, false);
    assert_eq!(shows(&mut window), Some(Shows::Left));
    for _ in 0..3 {
        space(&mut window, true, true);
    }
    assert_eq!(shows(&mut window), Some(Shows::Left));
    space(&mut window, false, false);
    space(&mut window, true, false);
    assert_eq!(shows(&mut window), Some(Shows::Right));
    space(&mut window, false, false);

    // Typed into a name it is a letter.
    click(&mut window, "More for old");
    click(&mut window, "Rename");
    space(&mut window, true, false);
    assert_eq!(shows(&mut window), Some(Shows::Right));
}

#[test]
fn both_layers_get_the_same_colours_until_comparing_ends() {
    let (_folder, mut window) = compare_two();
    let drawn = |window: &mut Window, place: usize| {
        let app = app(window);
        let layer = app.map.layers()[place].id();
        app.drawn_style(layer).unwrap()
    };
    let own = [style(&mut window, 0), style(&mut window, 1)];
    let range = |style: &Style| {
        let range = style.channels()[0].range.unwrap();
        (range.low(), range.high())
    };
    let (low, high) = (range(&own[1]).0, range(&own[0]).1);
    assert!(low < 110.0 && high > 150.0);

    click(&mut window, "Same colours");
    wait(&mut window, "the same colours", is_quiet);
    window.get_by_label(&format!("{low} to {high}"));
    for place in [0, 1] {
        assert_eq!(range(&drawn(&mut window, place)), (low, high));
        // What the layers remember, and a project would keep, stays.
        assert_eq!(style(&mut window, place), own[place]);
    }
    // A change of the left layer shows in both.
    let versions = |window: &mut Window| -> Vec<u64> {
        let app = app(window);
        app.visible()
            .map(|(_, shown)| shown.version.style)
            .collect()
    };
    let are_drawn_anew = |before: &[u64], after: &[u64]| {
        let mut both = before.iter().zip(after);
        both.all(|(before, after)| before < after)
    };
    let before = versions(&mut window);
    let layer = app(&mut window).map.layers()[1].id();
    let mut typed = own[1].clone();
    typed.channels_mut()[0].rule = geotiffy_core::Rule::Typed;
    typed.channels_mut()[0].range = geotiffy_core::Range::new(50.0, 60.0);
    app(&mut window).change_style(layer, typed);
    wait(&mut window, "the new range", is_quiet);
    assert_eq!(range(&drawn(&mut window, 0)), (50.0, high));
    let changed = versions(&mut window);
    assert!(are_drawn_anew(&before, &changed));

    window.key_press(Key::Escape);
    window.run_steps(2);
    wait(&mut window, "their own colours", is_quiet);
    assert_eq!(shows(&mut window), None);
    assert_eq!(drawn(&mut window, 0), own[0]);
    assert!(are_drawn_anew(&changed, &versions(&mut window)));
    let canvas = app(&mut window).canvas;
    assert_eq!(drawn_in(&mut window), [canvas]);
}

#[test]
fn a_click_tells_the_difference_between_the_two_layers() {
    let (_folder, mut window) = compare_two();
    click_map(&mut window, 60.0, 40.0);
    wait(&mut window, "the values", is_quiet);
    window.get_by_label("new minus old: +50");
    click(&mut window, "Swap");
    window.get_by_label("old minus new: -50");
    // Escape first takes away the values, and then the line.
    window.key_press(Key::Escape);
    window.run_steps(2);
    assert_eq!(shows(&mut window), Some(Shows::Both));
    window.key_press(Key::Escape);
    window.run_steps(2);
    assert_eq!(shows(&mut window), None);
}

#[test]
fn comparing_ends_with_either_layer() {
    let (_folder, mut window) = compare_two();
    click(&mut window, "Show new");
    assert_eq!(shows(&mut window), None);
    // A hidden layer is shown again to be compared.
    start(&mut window, "new", "old");
    assert_eq!(shows(&mut window), Some(Shows::Both));
    assert!(app(&mut window).map.layers()[0].is_visible);
    click(&mut window, "More for old");
    click(&mut window, "Remove from the map");
    assert_eq!(shows(&mut window), None);
    click(&mut window, "More for new");
    // There is nothing left to compare with.
    assert!(!is_enabled(&window, "Compare with"));
}

#[test]
fn layers_in_several_colours_keep_them() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let corner = (500_000.0, 4_983_000.0);
    test_files::write_bytes(&at("photo.tif"), (40, 30, 3), corner, 10.0, |x, y, band| {
        (x * 3 + y + band * 20) as u8
    });
    test_files::write_bytes(&at("heights.tif"), (40, 30, 1), corner, 10.0, |x, _, _| {
        x as u8
    });
    let mut window = open(&[&at("photo.tif"), &at("heights.tif")]);
    start(&mut window, "photo", "heights");
    let checkbox = window.get_by_role_and_label(egui::Role::CheckBox, "Same colours");
    assert!(checkbox.accesskit_node().is_disabled());
    click_map(&mut window, 60.0, 40.0);
    wait(&mut window, "the values", is_quiet);
    assert!(window.query_by_label_contains(" minus ").is_none());
}

#[test]
fn the_panel_says_whether_two_layers_hold_the_same() {
    let folder = tempfile::tempdir().unwrap();
    let files = [("old.tif", 0), ("new.tif", 3)].map(|(name, change)| {
        let path = folder.path().join(name);
        let size = (40, 30, 1);
        test_files::write_bytes(&path, size, (500_000.0, 4_983_000.0), 10.0, |x, y, _| {
            100 + if (x, y) == (7, 4) { change } else { 0 }
        });
        path
    });
    let mut window = open(&[&files[0], &files[1]]);
    click(&mut window, "More for old");
    click(&mut window, "Analyse");
    choose(&mut window, "Tool:", "Compare");
    click(&mut window, "Compare them");
    wait(&mut window, "the comparison", is_quiet);
    window.get_by_label("Comparison of old and new");
    for text in ["They differ.", "1 (0.08 %)", "3", "500075, 4982955"] {
        window.get_by_label(text);
    }
    let table = match app(&mut window).analysing.summing.table() {
        Some(Action::SaveTable { table, .. }) => table.csv(),
        _ => panic!("there is nothing to save"),
    };
    assert!(table.contains("\n1,1200,1,0,0,0.0025,"), "{table}");

    write_in(&mut window, "Tolerance:", "much");
    window.get_by_label("The tolerance is a number, 0 or more");
    write_in(&mut window, "Tolerance:", "3");
    click(&mut window, "Compare them");
    wait(&mut window, "the comparison", is_quiet);
    window.get_by_label("They are the same.");
    // The numbers are about a layer that is gone.
    click(&mut window, "More for new");
    click(&mut window, "Remove from the map");
    window.run_steps(2);
    assert!(window.query_by_label("They are the same.").is_none());
    window.get_by_label("There is no other layer");
}
