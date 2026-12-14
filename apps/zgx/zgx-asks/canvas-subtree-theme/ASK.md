# Ask: a canvas draws its tokens in the theme around it

**Priority: medium.** Wherever a theme is set on a part of the tree, a
canvas inside it draws in the wrong colours: Wavex's gallery in its light
mode (a `theme = "wavex-light"` on its root while the app's theme is dark),
and in the app every token the window's own theme overrides (`#shell` sets
`theme = ds.look.window_theme()`: the accent set throughout, the solid
material's surfaces, a plugin's theme preview).

**Today.** `docs/reference/media.md` says a canvas's `"$token"` colour is
"resolved in the canvas's theme while `draw` runs … so a theme change draws
it again". A canvas takes that theme from its build context, and has one
only by accident (`crates/zgx-script/src/lower.rs`, `Kind::Canvas`):

```rust
let theme = match cx.as_deref().map(Context::theme) {
    Some(theme) => theme,
    None => zgx::theme::Themes::of(&low.runtime).root().clone(),
};
```

`Node::needs_context` (`node.rs`) doesn't name `Kind::Canvas`, so a plain
canvas is built with no context and draws in the root theme, whatever
`theme` its ancestors set. It gets a context, and then the right theme, only
if something else asks for one, an eased property (`Source::Anim`) for
instance.

Seen as: the office floor (`ui/ds/office.luau`) under the gallery's light
theme drew its desks in the dark theme's `$surface.sunken` (`#000000c2`,
charcoal on a light floor) and its tiles and edges in the dark theme's
near-clear whites, so the floor was gone. The same canvas with
`opacity = ui.tween(state)` draws the light theme's, and follows a switch
between the two while it shows.

**Ask:** a canvas whose `draw` names a token (or every canvas) is built in
its context, as an `ui.svg` with a `tint` already is (`needs_context`: "An
icon's tint may be a theme token: it reads the scope"), so its tokens are
those of the theme around it and it draws again when that theme changes.

**Wavex meanwhile:** `ui/ds/office.luau` gives its two canvases an eased
opacity that never changes (`held`), only to be built in their place. The
design system's other canvases that name tokens (`ds/activity`,
`ds/context_usage`, `ds/file_tree`, `ds/session_row`, …) are as they were
and draw in the app's theme.

**Seen on:** zgx `95e8d09e` (Wavex's pin); Windows 11 26300, offscreen
(`src/audit_shots.rs`, `gallery:office` with `AUDIT_LIGHT=1`).
