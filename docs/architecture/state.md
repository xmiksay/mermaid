# State — architecture notes

Part of the [mermaid-svg architecture reference](../architecture.md).
Parser: `src/parse/state/` · Renderer: `src/svg/state/`.

- State `state X { ... }` is stored in `composites`; parallel regions are
  separated by `--`. Composites are **clusters, not nodes** (like flowchart
  subgraphs): the composite id is excluded from the sugiyama graph, and
  `compute_composite_boxes` (`src/svg/state/composite.rs`) computes each
  frame box **bottom-up**: a composite's box comes from its own immediate
  region members, and a member that is itself a nested composite contributes
  its own already-computed frame box wholesale rather than being flattened
  through to its descendant leaf states — so each nesting level reserves its
  own title-band headroom instead of an ancestor's box swallowing it. Members
  lay out inside a solid purple-bordered rounded frame with a filled lavender
  title band (theme `flow_node_stroke`/`flow_node_fill`) and a divider under the
  title, matching upstream, and an external transition naming the composite id
  clips to the frame box via `endpoint_clip` (a `StateEndClip` with
  `kind: None` → rect clip). The box reserves `FRAME_HEADER` of headroom above
  its members for the title; because that top edge can fall above the topmost
  laid-out node, `render` measures the min corner of every node, frame box,
  **and note box** (note extents are text-measured up front, same
  measure-then-shift pass) and shifts the whole drawing (`pos`/`boxes`/
  `dividers`, plus routed edge points) back into a positive `CANVAS_PAD`
  margin so the title band and notes are never clipped by the viewBox edges
  (issues #242, #367). Each transition's drawn curve (`transition_line`,
  shared with the drawing; self-loops included) then goes through
  `geometry::fit_edges`, which shifts further /
  grows the canvas only where an edge would leave it (#402). Synthesized `__start_N`/`__end_N`/`__hist_N` ids are
  registered in `existing` by `push_pseudo` so region-tracking counts them as
  members and their circles render inside the frame. Pseudo-state (start/end/
  fork/join) fills use `theme.fg` so they stay visible on the dark theme.
  Parallel regions (`--`) are disconnected components that the shared sugiyama
  layout would otherwise interleave, so `stack_regions` (`svg/state/composite.rs`)
  post-processes `pos`: it left-aligns each region and translates it into its own
  vertical band below the previous one, returning the y of each dashed divider
  (`stroke-dasharray="3 3"`) drawn between adjacent regions in `draw_composites`.
  Every node in a region shares one stacking offset, so `render` shifts each
  routed edge's polyline by its from-node's `node_offset` to keep edges tracking
  the moved states.
- State aliasing `state "description" as X` binds `X`'s display label to the
  quoted text (`parse_quoted_as` in `parse_state_decl`), so the id stays clean
  and a later transition referencing `X` reuses the same state — no phantom box
  named literally `"…" as X`. The composite header `state "label" as X {` reuses
  the same `parse_quoted_as`, so the cluster id is `X` (labelled with the quoted
  text) instead of the raw text becoming the id.
- A **bare state-id** on its own line (`s1`) declares that state (upstream's
  `statement: idStatement`); `is_bare_id` gates it to a single identifier token
  so a genuinely unknown multi-word statement still hard-errors, and a bare id
  inside a composite body joins the active region.
- State stereotypes: `parse_stereotype` (`parse/state/decl.rs`) maps both the
  `<<choice/fork/join/history>>` form and the `[[fork]]`/`[[join]]`/`[[choice]]`
  bracket alternates (upstream lexes the brackets as exact aliases) onto
  `StateKind`, so `state f [[fork]]` yields a real fork instead of a garbage
  `f [[fork]]` state.
- State `click X href "url"` / `click X call fn()` binds a `State.click`
  (`ClickAction`, reusing the flowchart `parse_click` — now `pub(crate)` in
  `parse/flowchart/click.rs`); the renderer wraps the state in the shared
  `open_click`/`close_click` (`svg/interact.rs`) `<a>`/`<g onclick>`. Parsing the
  `click` line before the `X : text` description branch keeps a URL's `://` colon
  from misrouting into a phantom state. `hide empty description` is consumed as a
  no-op (the static renderer always draws the id).
- State history pseudo-states parse to `StateKind::History { deep }`:
  `<<history>>` and `[H]` are shallow (`deep: false`), `[H*]` is deep. The
  bracket forms are handled in `canonicalize` like `[*]` (unique `__hist_N`
  id per occurrence); the stereotype form in `parse_state_decl`. The renderer
  draws a small circle with `H`/`H*` inside.
- State `note right of X: text` (one-liner) and `note left of X\n…\nend note`
  (multi-line) both land in `notes`. Notes are drawn after layout, so in a
  `TB`/`BT` diagram a state with a note beside it widens its layout footprint
  by the note (plus `NOTE_GAP`) on both sides: the note cannot land on a
  neighbour (#404).
- Transition labels get their place in the layout (#404): a label dummy in a
  label row between the two ranks; a labelled self-loop gets room to the
  right of its state and loops out through its label, its head square on
  the face. A state with a labelled self-loop keeps its side face for its
  loops (`src/svg/state/square.rs`): every routed end on it, head or tail,
  meets a flow face square instead — the ends on one face in the order
  their lines come from, near where they would have landed, a marker and
  a margin apart, kept off the corners — and the state grows along its
  flow faces to hold them (`face_for`). An end at a composite is clipped as
  before. A transition to or
  from a composite is not laid out, so its label keeps the midpoint
  placement (and can still land on a frame or a state beside it) — laying
  those out is #397.
