//! The chat composer and its mentions, driven as a person drives them: typed text, keys and clicks.

use std::path::PathBuf;

use zgx::input::{InputEvent, Key, Modifiers};
use zgx_script::{ScriptHost, Value, testing::TestApp};

const FIELD: &str = "role:textbox \"Message\"";

fn ui_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui")
}

fn chat() -> TestApp {
    chat_at((1200., 800.))
}

fn chat_at(size: (f32, f32)) -> TestApp {
    let path = ui_dir().join("composer_chat_fixture.luau");
    let app = TestApp::with_desktop(|runtime| ScriptHost::new(runtime, path));
    app.ui.scene.borrow_mut().resize(size.0, size.1);
    app.frames(25);
    assert_eq!(app.error(), None, "the fixture failed");
    app
}

/// Pictures of the composer in each state worth looking at, to `COMPOSER_SHOTS` (a folder), dark and light.
#[test]
#[ignore = "run on purpose: writes pictures for the visual audit"]
fn composer_shots() {
    let out = PathBuf::from(std::env::var("COMPOSER_SHOTS").expect("COMPOSER_SHOTS: where the pictures go"));
    std::fs::create_dir_all(&out).unwrap();
    let prefix = std::env::var("COMPOSER_SHOTS_PREFIX").unwrap_or_default();
    let only = std::env::var("COMPOSER_SHOTS_ONLY").ok();
    type Step = fn(&mut TestApp);
    let wide = (1200., 800.);
    let narrow = (520., 720.);
    let scenes: Vec<(&str, (f32, f32), Step)> = vec![
        ("empty", wide, |_| {}),
        ("focused", wide, |app| app.click(FIELD)),
        ("filled", wide, |app| app.type_text(FIELD, "Port the queue tray's reorder to zgx and keep the tuck")),
        ("multiline", wide, |app| {
            app.type_text(FIELD, "First the tray.\nThen the plan, folded when every step is done.\nThen both themes.\nAnd the narrow window, last.")
        }),
        ("chips", wide, |app| {
            app.type_text(FIELD, "Compare ");
            type_in(app, "@main");
            press(app, Key::Enter);
            type_in(app, "with what ");
            type_in(app, "@Long");
            press(app, Key::Enter);
            type_in(app, "said, then run ");
            type_in(app, "/review");
            press(app, Key::Enter);
        }),
        ("at", wide, |app| app.type_text(FIELD, "Look at @")),
        ("at-hits", wide, |app| app.type_text(FIELD, "Look at @comp")),
        ("at-none", wide, |app| app.type_text(FIELD, "Look at @zzzq")),
        ("at-loading", wide, |app| {
            open(app, "composer.search_hangs");
            app.type_text(FIELD, "Look at @src");
        }),
        ("slash", wide, |app| app.type_text(FIELD, "/")),
        ("slash-hits", wide, |app| app.type_text(FIELD, "/re")),
        ("slash-none", wide, |app| app.type_text(FIELD, "/zzzq")),
        ("dollar", wide, |app| app.type_text(FIELD, "Use $")),
        ("dollar-hits", wide, |app| app.type_text(FIELD, "Use $code")),
        ("dollar-none", wide, |app| app.type_text(FIELD, "Use $zzzq")),
        ("narrow", narrow, |app| app.type_text(FIELD, "Port the queue tray's reorder to zgx")),
        ("narrow-at", narrow, |app| app.type_text(FIELD, "Look at @")),
    ];
    for dark in [true, false] {
        for (name, size, step) in &scenes {
            if only.as_deref().is_some_and(|o| !o.split(',').any(|n| n == *name)) {
                continue;
            }
            let mut app = chat_at(*size);
            if !dark {
                open(&mut app, "theme_light");
            }
            open(&mut app, "go_s2");
            step(&mut app);
            app.frames(30);
            let file = out.join(format!("{prefix}{name}-{}.png", if dark { "dark" } else { "light" }));
            crate::audit_shots::picture(&mut app, *size, 1., dark, None, &file).unwrap();
            eprintln!("composer_shots: {}", file.display());
        }
    }
}

fn open(app: &mut TestApp, command: &str) {
    assert!(app.host.run_command(command), "no command {command}");
    app.settle();
    app.frames(30);
}

fn type_in(app: &mut TestApp, text: &str) {
    app.ui.dispatch(InputEvent::Text(text.into()));
    app.settle();
    app.frames(12);
}

fn press(app: &mut TestApp, key: Key) {
    app.ui.dispatch(InputEvent::KeyDown { key, modifiers: Modifiers::default(), repeat: false });
    app.settle();
    app.frames(8);
}

fn draft(app: &mut TestApp) -> String {
    let field = app.find(FIELD).expect("the composer");
    app.ui.editor_within(field).expect("its editor").value().get()
}

fn caret_at(app: &mut TestApp, at: usize) {
    let field = app.find(FIELD).expect("the composer");
    app.ui.editor_within(field).expect("its editor").set_selection(at, at);
    app.settle();
    app.frames(6);
}

fn menu(app: &mut TestApp) -> Option<zgx::scene::Rect> {
    app.find("#mention-popover")?;
    if !app.shown("#mention-popover") {
        return None;
    }
    Some(app.bounds("#mention-popover"))
}

/// Every text inside `node`, joined by spaces: a row's name (rich, for its highlight) and what's beside it.
fn words_in(app: &mut TestApp, node: zgx::scene::NodeId) -> String {
    use zgx::scene::NodeKind;
    let scene = app.ui.scene.borrow();
    let mut out = Vec::new();
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        match scene.kind(n) {
            NodeKind::Text { text, .. } if !text.is_empty() => out.push(text.to_string()),
            NodeKind::RichText { text, .. } => out.push(text.text().to_owned()),
            _ => {}
        }
        stack.extend(scene.children(n).iter().rev());
    }
    out.join(" ")
}

fn rows(app: &mut TestApp) -> Vec<String> {
    let mut out = Vec::new();
    for i in 1..40 {
        let Some(node) = app.find(&format!("#mention-{i}")) else {
            break;
        };
        out.push(words_in(app, node));
    }
    out
}

fn calls(app: &TestApp) -> String {
    app.host
        .states()
        .into_iter()
        .find(|(n, _)| n == "calls" || n.ends_with("::calls"))
        .map_or(String::new(), |(_, v)| match v {
            Value::Str(s) => s.to_string(),
            _ => String::new(),
        })
}

#[test]
#[ignore = "probe"]
fn probe_mentions() {
    let mut app = chat();
    open(&mut app, "go_s2");
    app.click(FIELD);
    app.frames(5);
    type_in(&mut app, "@");
    eprintln!("@ menu: {:?} rows {:?}", menu(&mut app), rows(&mut app));
    type_in(&mut app, "ma");
    eprintln!("@ma menu: {:?} rows {:?}", menu(&mut app), rows(&mut app));
    type_in(&mut app, "zzz");
    eprintln!("@mazzz menu: {:?} rows {:?} text {:?}", menu(&mut app), rows(&mut app), draft(&mut app));
    press(&mut app, Key::Enter);
    eprintln!("after enter: draft {:?} calls {}", draft(&mut app), calls(&app));

    // Mid-text.
    app.fill(FIELD, "hello world");
    app.frames(10);
    caret_at(&mut app, 6);
    type_in(&mut app, "@chat");
    eprintln!("mid @chat: draft {:?} menu {:?} rows {:?}", draft(&mut app), menu(&mut app), rows(&mut app));
    eprintln!("calls {}", calls(&app));

    // Does the menu walk with the caret?
    app.fill(FIELD, "");
    type_in(&mut app, "@");
    let a = menu(&mut app);
    type_in(&mut app, "comp");
    let b = menu(&mut app);
    eprintln!("walk: {a:?} -> {b:?}");
    // Tab.
    press(&mut app, Key::Tab);
    eprintln!("tab: draft {:?} menu {:?} rows {:?}", draft(&mut app), menu(&mut app), rows(&mut app));
    // Esc.
    app.fill(FIELD, "");
    type_in(&mut app, "@RE");
    press(&mut app, Key::Escape);
    eprintln!("esc: draft {:?} menu {:?} focused {:?}", draft(&mut app), menu(&mut app), app.ui.input.focused());
    // Click a row.
    app.fill(FIELD, "");
    type_in(&mut app, "@main");
    let field = app.find(FIELD).unwrap();
    let editor = app.ui.editor_within(field).unwrap().node;
    if app.find("#mention-1").is_some() {
        app.click("#mention-1");
        app.frames(10);
    }
    eprintln!("click: draft {:?} focus kept {}", draft(&mut app), app.ui.input.focused() == Some(editor));
    // In code.
    app.fill(FIELD, "see `x ");
    type_in(&mut app, "@ma");
    eprintln!("in code: menu {:?}", menu(&mut app));
    // Slash.
    app.fill(FIELD, "");
    type_in(&mut app, "/");
    eprintln!("slash: menu {:?} rows {:?}", menu(&mut app), rows(&mut app));
    type_in(&mut app, "rev");
    eprintln!("/rev: menu {:?} rows {:?}", menu(&mut app), rows(&mut app));
    // Email.
    app.fill(FIELD, "mail me at a");
    type_in(&mut app, "@b");
    eprintln!("email: menu {:?}", menu(&mut app));
}

#[test]
#[ignore = "probe"]
fn probe_field() {
    let mut app = chat();
    open(&mut app, "go_s2");
    let field = app.find(FIELD).unwrap();
    let editor = app.ui.editor_within(field).unwrap().node;
    app.click(FIELD);
    type_in(&mut app, "one");
    app.key_with(Key::Enter, Modifiers { shift: true, ..Default::default() });
    type_in(&mut app, "two");
    eprintln!("shift-enter: {:?}", draft(&mut app));
    press(&mut app, Key::Enter);
    eprintln!("sent: draft {:?} focused {} calls {}", draft(&mut app), app.ui.input.focused() == Some(editor), calls(&app));
    // Draft per chat.
    type_in(&mut app, "for s2");
    open(&mut app, "go_s1");
    eprintln!("s1 draft {:?}", draft(&mut app));
    let field = app.find(FIELD).unwrap();
    let editor = app.ui.editor_within(field).unwrap().node;
    eprintln!("s1 focused {}", app.ui.input.focused() == Some(editor));
    type_in(&mut app, "for s1");
    open(&mut app, "go_s2");
    eprintln!("s2 draft {:?}", draft(&mut app));
    // Undo after a mention.
    app.fill(FIELD, "x ");
    type_in(&mut app, "@main");
    press(&mut app, Key::Enter);
    eprintln!("picked: {:?}", draft(&mut app));
    app.keys("cmd+z");
    app.frames(5);
    eprintln!("undo: {:?}", draft(&mut app));
    app.keys("cmd+shift+z");
    app.frames(5);
    eprintln!("redo: {:?}", draft(&mut app));
    // Copy with a chip.
    app.keys("cmd+a");
    app.keys("cmd+c");
    eprintln!("copied: {:?}", app.desktop.as_ref().unwrap().clipboard());
    // Click on the card's empty top-left padding.
    app.fill(FIELD, "first line\nsecond line");
    app.frames(20);
    let f = app.bounds(FIELD);
    eprintln!("field {f:?}");
    let pill = app.bounds("#chat-composer");
    eprintln!("composer {pill:?}");
    // Blur, then click the card left of the text, at the second line's height.
    press(&mut app, Key::Escape);
    eprintln!("after esc focused {}", app.ui.input.focused() == Some(editor));
    zgx_script::driver::click_at(&mut app.ui, zgx::scene::Rect { x: pill.x + 4., y: f.y + f.height - 6., width: 1., height: 1. });
    app.settle();
    app.frames(6);
    let ed = app.ui.editor_within(field).unwrap();
    eprintln!("card click: focused {} selection {:?}", app.ui.input.focused() == Some(editor), ed.selection());
}

fn card_edge(app: &mut TestApp) -> String {
    use zgx::scene::NodeKind;
    let node = app.target("#composer-card").expect("the composer's card");
    match app.ui.scene.borrow().kind(node) {
        NodeKind::Panel { quad, .. } | NodeKind::Quad(quad) => format!("{:?}", quad.border_color),
        other => panic!("the card is no quad: {other:?}"),
    }
}

fn in_session() -> TestApp {
    let mut app = chat();
    open(&mut app, "go_s2");
    app.click(FIELD);
    app.frames(5);
    app
}

// M1, M2
#[test]
fn the_mention_menu_shrinks_towards_its_at_sign_as_results_narrow() {
    let mut app = in_session();
    type_in(&mut app, "Look at @");
    let at = menu(&mut app).expect("@ opens the menu");
    for typed in ["c", "o", "m", "p"] {
        type_in(&mut app, typed);
        let now = menu(&mut app).unwrap_or_else(|| panic!("still open after {typed}: {}", draft(&mut app)));
        assert!((now.x - at.x).abs() < 0.5, "the menu walked with the caret: {at:?} -> {now:?}");
        assert!(((now.y + now.height) - (at.y + at.height)).abs() < 0.5, "the lower edge moved: {at:?} -> {now:?}");
    }
    assert!(menu(&mut app).unwrap().height < at.height, "one hit should take less space");
}

// M3
#[test]
fn a_mention_typed_mid_text_searches_what_stands_before_the_caret() {
    let mut app = in_session();
    type_in(&mut app, "hello  world");
    caret_at(&mut app, 6);
    type_in(&mut app, "@chat");
    assert_eq!(draft(&mut app), "hello @chat world");
    assert!(calls(&app).contains("search:s2:chat,"), "searched: {}", calls(&app));
    assert!(rows(&mut app).iter().any(|r| r.contains("chat") && r.contains(".rs")), "src/chat.rs is offered: {:?}", rows(&mut app));
}

// M4
#[test]
fn while_the_files_are_searched_the_menu_says_so() {
    let mut app = in_session();
    open(&mut app, "composer.search_hangs");
    type_in(&mut app, "@src");
    assert!(menu(&mut app).is_some(), "open while searching");
    assert!(app.find("#mention-loading").is_some_and(|_| app.shown("#mention-loading")), "a loading row:\n{}", app.tree());
}

// M5
#[test]
fn no_results_explains_the_empty_list_and_leaves_keys_to_the_field() {
    let mut app = in_session();
    type_in(&mut app, "@zzzq");
    assert!(menu(&mut app).is_some());
    assert!(app.texts().iter().any(|text| text.contains("zzzq") && text.contains("Nothing matches")), "expected a scoped empty state: {:?}", app.texts());
    app.key_with(Key::Enter, Modifiers { shift: true, ..Default::default() });
    assert_eq!(draft(&mut app), "@zzzq\n", "shift+enter breaks the line, nothing swallowed");
}

// M6
#[test]
fn tab_takes_the_marked_mention() {
    let mut app = in_session();
    type_in(&mut app, "@comp");
    press(&mut app, Key::Tab);
    assert_eq!(draft(&mut app), "composer.luau ", "tab took the file");
    assert_eq!(menu(&mut app), None);
}

// M7
#[test]
fn agents_come_first_and_can_be_mentioned() {
    let mut app = in_session();
    type_in(&mut app, "@");
    let all = rows(&mut app);
    assert!(all.first().is_some_and(|r| r.contains("Maya")), "agents first: {all:?}");
    type_in(&mut app, "jo");
    press(&mut app, Key::Enter);
    assert_eq!(draft(&mut app), "Jonas ", "the agent is a chip by its name");
}

// M8
#[test]
fn the_search_forgives_gaps_and_a_slip() {
    let mut app = in_session();
    type_in(&mut app, "/rvw");
    assert!(rows(&mut app).first().is_some_and(|r| r.contains("/review")), "gaps: {:?}", rows(&mut app));
    app.fill(FIELD, "");
    type_in(&mut app, "/reveiw");
    assert!(rows(&mut app).first().is_some_and(|r| r.contains("/review")), "a slip: {:?}", rows(&mut app));
}

// M10, M11
#[test]
fn every_trigger_opens_one_quiet_list() {
    let mut app = in_session();
    for trigger in ["@", "/", "$"] {
        app.fill(FIELD, "");
        type_in(&mut app, trigger);
        assert!(menu(&mut app).is_some(), "{trigger} opens");
        assert!(app.find("#mention-launcher").is_some(), "{trigger}: the one launcher");
        assert!(app.find("#mention-popover >> role:tab").is_none(), "{trigger}: no tabs");
        assert!(app.find("#mention-keys").is_some(), "{trigger}: keyboard hints");
        assert!(!app.texts().iter().any(|t| t.ends_with(" results")), "{trigger}: no count");
    }
}

// M12
#[test]
fn an_at_sign_in_inline_code_opens_nothing() {
    let mut app = in_session();
    type_in(&mut app, "see `x ");
    type_in(&mut app, "@ma");
    assert_eq!(menu(&mut app), None);
}

// M14
#[test]
fn a_burst_of_typing_searches_once() {
    let mut app = in_session();
    for c in ["@", "c", "h", "a"] {
        app.ui.dispatch(InputEvent::Text(c.into()));
        app.settle();
        app.frames(1);
    }
    app.frames(40);
    let searched = calls(&app).matches("search:s2:").count();
    assert_eq!(searched, 1, "one search for the burst: {}", calls(&app));
}

// F1
#[test]
fn a_focused_field_darkens_the_cards_edge_without_a_ring() {
    let mut app = chat();
    open(&mut app, "go_s2");
    // Away from the field: a click on the transcript's blank room.
    zgx_script::driver::click_at(&mut app.ui, zgx::scene::Rect { x: 40., y: 300., width: 1., height: 1. });
    app.settle();
    app.frames(10);
    let field = app.find(FIELD).unwrap();
    let editor = app.ui.editor_within(field).unwrap().node;
    assert_ne!(app.ui.input.focused(), Some(editor), "the field let go");
    let rest = card_edge(&mut app);
    app.click(FIELD);
    app.frames(10);
    assert_ne!(card_edge(&mut app), rest, "focus shows on the edge");
}

// F2
#[test]
fn a_click_beside_the_text_puts_the_caret_on_that_line() {
    let mut app = in_session();
    type_in(&mut app, "first line\nsecond line");
    app.frames(20);
    let field = app.find(FIELD).unwrap();
    let f = app.bounds(FIELD);
    let card = app.bounds("#composer-card");
    zgx_script::driver::click_at(&mut app.ui, zgx::scene::Rect { x: 40., y: 300., width: 1., height: 1. });
    app.settle();
    // Left of the text, level with its second line.
    zgx_script::driver::click_at(&mut app.ui, zgx::scene::Rect { x: card.x + 3., y: f.y + f.height * 0.6, width: 1., height: 1. });
    app.settle();
    app.frames(6);
    let editor = app.ui.editor_within(field).unwrap();
    assert_eq!(app.ui.input.focused(), Some(editor.node));
    assert_eq!(editor.selection(), (11, 11), "at the start of the second line");
}

// F3
#[test]
fn copying_a_draft_with_a_chip_copies_readable_words() {
    let mut app = in_session();
    type_in(&mut app, "see ");
    type_in(&mut app, "@main");
    press(&mut app, Key::Enter);
    type_in(&mut app, "now");
    // As the window's keys and its Edit menu do it.
    let desktop = app.desktop.clone().unwrap();
    assert!(app.ui.edit_command(zgx::widgets::EditCommand::SelectAll, &*desktop));
    assert!(app.ui.edit_command(zgx::widgets::EditCommand::Copy, &*desktop));
    let copied = desktop.clipboard();
    assert!(copied.contains("see") && copied.contains("main.rs") && copied.contains("now"), "copied {copied:?}");
}

/// The card's height and where the field's text starts, as the frame shows them.
fn shape(app: &mut TestApp) -> (f32, f32) {
    let card = app.bounds("#composer-card");
    let field = app.bounds(FIELD);
    (card.height, field.x)
}

/// One character typed (or, `None`, one erased), and the shape of each frame after it until it rests.
fn step_frames(app: &mut TestApp, typed: Option<&str>) -> Vec<(f32, f32)> {
    match typed {
        Some(t) => {
            app.ui.dispatch(InputEvent::Text(t.into()));
        }
        None => {
            app.ui.dispatch(InputEvent::KeyDown { key: Key::Backspace, modifiers: Modifiers::default(), repeat: false });
        }
    }
    let mut seen = vec![];
    for _ in 0..30 {
        app.frames(1);
        seen.push(shape(app));
    }
    seen
}

/// Draws the scene as it stands now, with real text, cropped to the composer and the room over it, to `path`.
fn frame_picture(app: &mut TestApp, gpu: &mut zgx_gpu::GpuRenderer, path: &std::path::Path) {
    app.ui.prepare_frame();
    let _ = app.ui.scene.borrow_mut().flush();
    let (w, h) = (1200u32, 800u32);
    let all = [zgx::scene::Rect { x: 0., y: 0., width: w as f32, height: h as f32 }];
    gpu.render(&app.ui.scene.borrow(), &all).unwrap();
    let mut rgba = gpu.readback().unwrap();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3] as u32;
        for (c, back) in [0x1du32, 0x1d, 0x22].into_iter().enumerate() {
            px[c] = (px[c] as u32 + back * (255 - a) / 255).min(255) as u8;
        }
        px[3] = 255;
    }
    let (x0, y0, cw, ch) = (260u32, 560u32, 680u32, 220u32);
    let mut cropped = Vec::new();
    for row in y0..y0 + ch {
        let start = ((row * w + x0) * 4) as usize;
        cropped.extend_from_slice(&rgba[start..start + (cw * 4) as usize]);
    }
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), cw, ch);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&cropped).unwrap();
}

/// Pictures, frame by frame, of the field opening as a line runs over and closing as it is erased, to `COMPOSER_SHOTS` (probe-open-*, probe-close-*).
#[test]
#[ignore = "probe"]
fn probe_wrap_frames() {
    let out = PathBuf::from(std::env::var("COMPOSER_SHOTS").unwrap());
    let mut app = in_session();
    let mut gpu = zgx_gpu::GpuRenderer::new(1200, 800).unwrap();
    gpu.set_scale_factor(1.);
    for font in crate::fonts() {
        font.unwrap().install(&mut gpu.text_system().borrow_mut());
    }
    gpu.install_text(&mut app.ui.scene.borrow_mut());
    app.ui.refresh_text_geometry();
    app.frames(30);
    let words = "Port the queue tray's reorder to zgx and keep the tuck, then fold the plan when every step is done, and then the narrow window";
    let rest = shape(&mut app);
    let mut opened = false;
    for ch in words.chars() {
        app.ui.dispatch(InputEvent::Text(ch.to_string().as_str().into()));
        let mut seen = vec![];
        for f in 0..8 {
            app.frames(1);
            frame_picture(&mut app, &mut gpu, &out.join(format!("probe-open-{f}.png")));
            seen.push(shape(&mut app));
        }
        if seen.iter().any(|s| (s.0 - rest.0).abs() > 0.5) {
            eprintln!("opened at {ch:?}: {seen:?}");
            opened = true;
            break;
        }
        app.frames(20);
    }
    assert!(opened);
    app.frames(30);
    for n in 0..8 {
        app.ui.dispatch(InputEvent::KeyDown { key: Key::Backspace, modifiers: Modifiers::default(), repeat: false });
        let mut seen = vec![];
        for f in 0..8 {
            app.frames(1);
            frame_picture(&mut app, &mut gpu, &out.join(format!("probe-close-{f}.png")));
            seen.push(shape(&mut app));
        }
        if seen.iter().any(|s| (s.0 - 120.).abs() > 0.5) {
            eprintln!("closed after {} erased: {seen:?}", n + 1);
            break;
        }
        app.frames(20);
    }
}

/// How far along `seen` is from `from` to `to`, by the card's height (0) and by where the text starts (1), each 0..1.
fn along(seen: (f32, f32), from: (f32, f32), to: (f32, f32)) -> (f32, f32) {
    ((seen.0 - from.0) / (to.0 - from.0), (seen.1 - from.1) / (to.1 - from.1))
}

/// Each frame of a change of shape goes one way, takes no leap (an ease-out's first frame takes the most: under 40% of the way), passes through several frames, and keeps the text where the card has room for it.
fn one_move(seen: &[(f32, f32)], from: (f32, f32), to: (f32, f32), opening: bool, what: &str) {
    let mut last = (0., 0.);
    for (f, s) in seen.iter().enumerate() {
        let (h, x) = along(*s, from, to);
        assert!(h >= last.0 - 0.001 && x >= last.1 - 0.001, "{what}: frame {f} goes back: {seen:?}");
        assert!(h - last.0 <= 0.4 && x - last.1 <= 0.4, "{what}: frame {f} leaps: {seen:?}");
        // Opening, the text moves over the + no sooner than the card has grown under it; closing, it is back beside the + no later than the card has shrunk.
        if opening {
            assert!(x <= h + 0.05, "{what}: frame {f} has the text over the + before the card has room: {seen:?}");
        } else {
            assert!(x >= h - 0.05, "{what}: frame {f} has the text over the + of a card already low: {seen:?}");
        }
        last = (h, x);
    }
    let between = seen.iter().filter(|s| { let (h, _) = along(**s, from, to); h > 0.01 && h < 0.99 }).count();
    assert!(between >= 8, "{what}: only {between} frames between: {seen:?}");
    assert!((last.0 - 1.).abs() < 0.01 && (last.1 - 1.).abs() < 0.01, "{what}: it comes to rest where it goes: {seen:?}");
}

// F4: the field opens to more lines and closes again in one move, and a letter more or less at the edge doesn't switch it back and forth.
#[test]
fn the_field_opens_and_closes_in_one_move_and_a_letter_at_the_edge_does_not_switch_it() {
    let mut app = in_session();
    let line = shape(&mut app);
    let words = "Port the queue tray's reorder to zgx and keep the tuck, then fold the plan when every step is done, and then the narrow window";
    let mut opening = None;
    let mut last = ' ';
    for ch in words.chars() {
        let seen = step_frames(&mut app, Some(&ch.to_string()));
        if seen.iter().any(|s| (s.0 - line.0).abs() > 0.5) {
            opening = Some(seen);
            last = ch;
            break;
        }
    }
    let opening = opening.expect("a line too long for one opens the field");
    let open = *opening.last().unwrap();
    assert!(open.0 > line.0 + 20. && open.1 < line.1 - 10., "it opened to more lines, the text over the +: {line:?} → {open:?}");
    one_move(&opening, line, open, true, "opening");

    // A letter less, and the same letter again: it stays open, still.
    for step in [None, Some(last.to_string())] {
        let seen = step_frames(&mut app, step.as_deref());
        assert!(seen.iter().all(|s| *s == open), "a letter at the edge switched it: {seen:?}");
    }

    // Erased back, it closes after a few letters, not at the first.
    let mut erased = 0;
    let closing = loop {
        erased += 1;
        assert!(erased < 20, "it never closed");
        let seen = step_frames(&mut app, None);
        if seen.iter().any(|s| *s != open) {
            break seen;
        }
    };
    assert!(erased >= 2, "it closed at the first letter erased");
    one_move(&closing, open, line, false, "closing");
    assert_eq!(*closing.last().unwrap(), line);

    // And the letter typed again leaves it closed.
    let seen = step_frames(&mut app, Some("x"));
    assert!(seen.iter().all(|s| *s == line), "a letter at the edge switched it: {seen:?}");
}

// Many agents, some with little said of them: the list holds a handful until something is typed, and finds any of them by name.
#[test]
fn many_agents_show_a_handful_and_any_is_found_by_typing() {
    let mut app = in_session();
    open(&mut app, "composer.crowd");
    assert_eq!(app.error(), None);
    type_in(&mut app, "@");
    assert_eq!(app.error(), None);
    let shown = rows(&mut app);
    let agents: Vec<_> = shown.iter().filter(|r| r.starts_with("Agent ")).collect();
    assert_eq!(agents.len(), 5, "a handful of agents, then the files: {shown:?}");
    assert_eq!(shown[0], "Agent A1 Chief of staff · Build box", "{shown:?}");
    // Role or device unknown: the row says what is known, and only that.
    assert!(shown.contains(&"Agent C3 Build box".to_owned()) && shown.contains(&"Agent D4 Teammate".to_owned()), "{shown:?}");
    assert!(shown.iter().any(|r| r.starts_with("chat .rs")), "the files follow: {shown:?}");
    // The twenty-sixth, far past the handful, by a few letters of its name.
    type_in(&mut app, "z26");
    let found = rows(&mut app);
    assert_eq!(found.first().map(String::as_str), Some("Agent Z26 Teammate · MacBook Pro"), "{found:?}");
    press(&mut app, Key::Enter);
    assert_eq!(draft(&mut app), "Agent Z26 ");
    // The one with no name yet is no row, and nothing broke.
    assert_eq!(app.error(), None);
}

/// The words the last `chat.send` of chat `chat` carried, as the fixture heard them.
fn sent_to(app: &TestApp, chat: &str) -> String {
    let all = calls(app);
    let marker = format!("send:{chat}:");
    all.rfind(&marker).map(|at| all[at + marker.len()..].to_owned()).unwrap_or_default()
}

/// Mentions Jonas, the fixture's backend agent, in chat s2 and sends it.
fn mention_jonas(app: &mut TestApp) {
    app.type_text(FIELD, "ask ");
    type_in(app, "@Jon");
    press(app, Key::Enter);
    type_in(app, "about the queue");
    press(app, Key::Enter);
    app.frames(30);
}

// An agent mentioned goes out as a reference to that agent: its id in the words, and under them who it is and how to give it work.
#[test]
fn an_agent_mentioned_goes_as_a_reference_to_that_agent() {
    let mut app = in_session();
    mention_jonas(&mut app);
    let sent = sent_to(&app, "s2");
    assert!(sent.starts_with("ask [Jonas](wavex-agent:jonas) about the queue"), "{sent}");
    assert!(sent.contains("assign_task"), "how to give it work: {sent}");
    assert!(sent.contains("- [Jonas](wavex-agent:jonas): id jonas, role Backend, on Build box"), "who it is: {sent}");
    assert_eq!(app.error(), None);
}

/// The transcript's whole tree, past the first lines `TestApp::tree` stops at.
fn transcript(app: &mut TestApp) -> String {
    let node = app.find("#transcript").expect("the transcript");
    let options = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
    let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, Some(node), &options);
    zgx_script::driver::tree_lines_text(&lines, hidden)
}

// In the person's own conversation the agent is a chip (a link with its picture), the lines for the agent stay out of sight, and a click opens the agent's chat.
#[test]
fn a_mentioned_agent_is_a_chip_in_the_conversation_that_opens_its_chat() {
    let mut app = in_session();
    mention_jonas(&mut app);
    let tree = transcript(&mut app);
    assert!(tree.contains("text \"ask Jonas about the queue\""), "the words as written: {tree}");
    assert!(tree.contains("link \"Jonas\""), "Jonas as a chip: {tree}");
    assert!(!tree.contains("assign_task") && !tree.contains("wavex-agent"), "nothing meant for the agent shows: {tree}");
    app.click("#transcript >> role:link \"Jonas\"");
    app.settle();
    app.frames(30);
    let after_send = calls(&app).rsplit_once("on Build box").map(|(_, rest)| rest.to_owned()).unwrap_or_default();
    assert!(after_send.contains("open:s1"), "Jonas's own chat opens: {}", calls(&app));
    assert_eq!(app.error(), None);
}

// Mentioned in its own chat, an agent is only its name: nothing goes with it.
#[test]
fn the_agent_a_chat_is_with_mentioned_there_is_only_its_name() {
    let mut app = chat();
    open(&mut app, "go_s1");
    app.click(FIELD);
    app.frames(5);
    app.type_text(FIELD, "ask ");
    type_in(&mut app, "@Jon");
    press(&mut app, Key::Enter);
    type_in(&mut app, "about the queue");
    press(&mut app, Key::Enter);
    app.frames(30);
    let sent = sent_to(&app, "s1");
    assert_eq!(sent, "ask @Jonas about the queue");
}

// In the dock's chat panel too, a message's agent is a chip, the lines for the agent stay out of sight, and a click opens that agent's chat beside the strip.
#[test]
fn in_the_dock_a_mentioned_agent_is_a_chip_that_opens_its_chat() {
    let path = ui_dir().join("dock_fixture.luau");
    let mut app = TestApp::with_desktop(|runtime| ScriptHost::new(runtime, path));
    app.ui.scene.borrow_mut().resize(900., 760.);
    app.frames(25);
    assert!(app.host.run_command("dock_fixture.open"));
    app.frames(40);
    assert_eq!(app.error(), None);
    let all = zgx_script::driver::TreeOptions { budget: 100_000, ..Default::default() };
    let (lines, hidden) = zgx_script::driver::tree_lines(&app.ui, &app.handle, None, &all);
    let tree = zgx_script::driver::tree_lines_text(&lines, hidden);
    assert!(tree.contains("link \"Otto\""), "Otto as a chip: {tree}");
    assert!(!tree.contains("assign_task") && !tree.contains("wavex-agent"), "nothing meant for the agent shows: {tree}");
    app.click("role:link \"Otto\"");
    app.frames(20);
    let opened = app.host.states().into_iter().find(|(n, _)| n == "dock_opened" || n.ends_with("::dock_opened")).map(|(_, v)| v);
    assert!(matches!(&opened, Some(Value::Str(s)) if s.as_ref() == "otto"), "Otto's chat opens: {opened:?}");
    assert_eq!(app.error(), None);
}

/// Pictures of an agent mentioned, to `COMPOSER_SHOTS` (maya-*): its chip in the field, the message sent with it in the conversation, and the dock's panel with one, dark and light.
#[test]
#[ignore = "run on purpose: writes pictures for the visual audit"]
fn maya_shots() {
    let out = PathBuf::from(std::env::var("COMPOSER_SHOTS").expect("COMPOSER_SHOTS: where the pictures go"));
    std::fs::create_dir_all(&out).unwrap();
    for dark in [true, false] {
        let tone = if dark { "dark" } else { "light" };
        for sent in [false, true] {
            let mut app = chat();
            if !dark {
                open(&mut app, "theme_light");
            }
            open(&mut app, "go_s2");
            app.click(FIELD);
            app.type_text(FIELD, "Could ");
            type_in(&mut app, "@May");
            press(&mut app, Key::Enter);
            type_in(&mut app, "look at the header spacing?");
            if sent {
                press(&mut app, Key::Enter);
            }
            app.frames(30);
            let file = out.join(format!("maya-{}-{tone}.png", if sent { "sent" } else { "field" }));
            crate::audit_shots::picture(&mut app, (1200., 800.), 1., dark, None, &file).unwrap();
        }
        let path = ui_dir().join("dock_fixture.luau");
        let mut app = TestApp::with_desktop(|runtime| ScriptHost::new(runtime, path));
        app.ui.scene.borrow_mut().resize(900., 760.);
        app.frames(25);
        assert!(app.host.run_command(if dark { "dock_fixture.dark" } else { "dock_fixture.light" }));
        assert!(app.host.run_command("dock_fixture.open"));
        app.frames(40);
        crate::audit_shots::picture(&mut app, (900., 760.), 1., dark, None, &out.join(format!("maya-dock-{tone}.png"))).unwrap();
    }
}

#[test]
fn quote_luau_suite_passes() {
    // Every test of `ui/tests/quote.test.luau` is named "quote: …".
    let report = zgx_script::test_runner::run(&ui_dir(), Some("quote: "), |outcome| {
        if let Some(failure) = &outcome.failure {
            eprintln!("{}: {failure}", outcome.name);
        }
    })
    .expect("quote test runs");
    assert!(report.outcomes.len() >= 7, "the quote tests ran: {report:?}");
    assert_eq!(report.failed(), 0, "{report:?}");
}
