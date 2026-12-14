# Ask: `anime.animate` on a state that holds a table animates its number fields

**Priority: low.** Nothing a user sees waits on it; a design-system part
carries a second state to get the same motion.

**Today.** `docs/reference/anime.md` (Targets) says a state animates as "its
number, or a table's number fields". A state target is written whole,
whatever the key: `Target::State` reads `value_to_v(state)` and writes
`s.set(v_to_value(v, unit))` for every key
(`crates/zgx-script/src/anime/target.rs`, `read` and `write`). So

```luau
local view = ui.state("view", { x = 0, y = 0, scale = 1, fitted = true })
anime.animate(view, { x = 120, y = 40, scale = 1.5, duration = 200 })
```

leaves `view` holding a number after the first frame (the last key written),
and whatever reads `view:get().x` fails with `attempt to index number with
'x'`. A state holding one number works as documented.

The script lint points the other way: an `onUpdate` that writes such a state
each frame is `per-frame-state`, and its advice is "give the state as the
target". For a table state that advice can't be followed.

**Ask**, either:

1. a state holding a table animates the named number fields and keeps the
   rest (as a plain Luau table target already does), written once per frame
   as one value so readers run once; or
2. the docs and the lint's advice say a state target is one number.

**A smaller one beside it.** `animated-zoom` fires on the key `zoom` of any
`anime.animate` params, also when the target is a plain table or a state
(`anime.animate(probe, { zoom = 1.5 })`), where no node's `zoom` is animated.
It could look at the target, or leave table and state targets alone.

**Wavex meanwhile:** `apps/zgx/ui/ds/office.luau` keeps the camera (`{ x, y,
scale, fitted }`) as the state the page owns and eases a move with a second
state, one number from 0 to 1 (`anime.animate(glide, { value = 1 })`); what
shows on the way is worked out between where the camera was and the view.
With the ask, the view itself would be the target and `glide`, `origin` and
`between` would go.

**Seen on:** zgx `95e8d09e` (Wavex's pin); Windows 11 26300.
