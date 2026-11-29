# State — architecture notes

Part of the [mermaid-svg architecture reference](../architecture.md).
Parser: `src/parse/state/` · Renderer: `src/svg/state/`.

- State `state X { ... }` is stored in `composites`; parallel regions are
  separated by `--`. Composites are **clusters, not nodes** (like flowchart
  subgraphs): the composite id is excluded from the sugiyama graph and each
  composite is a layout cluster (#397, `src/svg/state/cluster.rs`,
  `Composites`), so its frame holds its states — nested composites'
  included — and no other state: the same compound layout as flowchart
  subgraphs (a composite no transition crosses is laid out on its own and
  placed as one block). The padding reserves `FRAME_HEADER` above the
  members for the title on the screen's top side (mapped into layout space
  per direction), `FRAME_PAD` elsewhere, and a least width for the bold
  title; `Layout::cluster_box` gives every frame. Members lay out inside a
  solid purple-bordered rounded frame with a filled lavender title band
  (theme `flow_node_stroke`/`flow_node_fill`) and a divider under the
  title, matching upstream. A transition naming the composite id is laid
  out to a state inside it (the first no other member enters, or — leaving
  it — leaves; flagged in `Graph::cluster_ends`) and cut where it reaches
  the frame (`graph_edges::cut_at_box`), a point clip on the border; one
  between a member and its own composite (or nested composites) is not laid
  out and runs straight, clipped to the frame box (`endpoint_clip`,
  `kind: None`). The renderer measures the min corner of every node, frame
  box, **and note box** (note extents are text-measured up front, same
  measure-then-shift pass) and shifts the whole drawing (`pos`/`boxes`/
  `dividers`, plus routed edge points) back into a positive `CANVAS_PAD`
  margin so the title band and notes are never clipped by the viewBox edges
  (issues #242, #367). Each transition's drawn curve (`transition_line`,
  shared with the drawing; self-loops included) then goes through
  `geometry::fit_edges`, which shifts further / grows the canvas only where
  an edge would leave it (#402). Synthesized `__start_N`/`__end_N`/`__hist_N`
  ids are registered in `existing` by `push_pseudo` so region-tracking
  counts them as members and their circles render inside the frame.
  Pseudo-state (start/end/fork/join) fills use `theme.fg` so they stay
  visible on the dark theme. **Parallel regions** (`--`) are clusters of
  their own inside the composite (padded half a `REGION_GAP`, never drawn),
  stacked along the flow by layout-only edges from each region's last
  states to the next region's first (`Composites::stacking`: the states
  nothing in the region follows / precedes, or all of a region that is one
  cycle); a dashed divider (`stroke-dasharray="3 3"`) is drawn half-way
  between two neighbouring regions' frames, across the composite (down it
  in an `LR`/`RL` diagram) — moved within that gap off any transition label
  lying across it (`composite::clear_dividers`). A transition the layout does
  not see leaves the composite holding its state by the nearest side below
  the title band, a composite's to one holding it crosses the gap
  between their frames, and a composite's to itself loops out of its
  frame's right side and back, nested and labelled as a flowchart
  subgraph's (`frame_ends::FrameLoops`, other ends skirting them); the
  ends of transitions on one frame are spaced side by side as a
  flowchart subgraph's (`FrameLoops::settle` over `frame_space::settle`,
  #397).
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
  before. A transition to or from a composite is laid out (#397) and its
  label gets a label row like any other, outside the composite (beside its
  frame when the transition spans no rank outside it).
