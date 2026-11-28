//! Requirement relations: the marker defs, each relation's dashed or solid
//! line, and its `<<kind>>` label on upstream's light-gray patch.

use crate::parse::{ReqRelation, ReqRelationKind};

use super::super::builder::{curve_basis_path, SvgBuilder};
use super::super::label_layout::{layout_edge_labels, LabelSlot};
use super::super::theme::Theme;
use super::angle_wrap;

/// A relation's clipped polyline and, when the layout gave it one, its
/// label's place.
pub(super) type Line = (Vec<(f64, f64)>, Option<(f64, f64)>);

/// The label's patch height.
const LABEL_H: f64 = 16.0;

fn kind_word(kind: ReqRelationKind) -> &'static str {
    match kind {
        ReqRelationKind::Contains => "contains",
        ReqRelationKind::Copies => "copies",
        ReqRelationKind::Derives => "derives",
        ReqRelationKind::Satisfies => "satisfies",
        ReqRelationKind::Verifies => "verifies",
        ReqRelationKind::Refines => "refines",
        ReqRelationKind::Traces => "traces",
    }
}

/// The `<<kind>>` label patch's size.
pub(super) fn label_size(kind: ReqRelationKind, font_size: f64) -> (f64, f64) {
    // Width from the displayed glyphs (`<<kind>>`), not the entity-coded
    // form that carries the `#lt;`/`#gt;` sentinels.
    let text = format!("<<{}>>", kind_word(kind));
    let w = super::super::metrics::text_width(&text, 5.5, font_size);
    ((w + 14.0).max(60.0), LABEL_H)
}

pub(super) fn define_markers(svg: &mut SvgBuilder, edge: &str, fill: &str) {
    // Upstream's relation arrowhead is a small *open* (line) chevron, not a
    // filled triangle: a stroked `M…L…L…` V with no `fill` and no closing `z`.
    svg.defs_raw(&format!(
        "<marker id=\"req-arrow\" viewBox=\"0 0 10 10\" refX=\"9\" refY=\"5\" \
         markerWidth=\"8\" markerHeight=\"8\" orient=\"auto-start-reverse\">\
         <path d=\"M1,1 L9,5 L1,9\" fill=\"none\" stroke=\"{edge}\" stroke-width=\"1.5\"/></marker>"
    ));
    svg.defs_raw(&format!(
        "<marker id=\"req-contains\" viewBox=\"0 0 20 20\" refX=\"19\" refY=\"10\" \
         markerWidth=\"18\" markerHeight=\"18\" orient=\"auto-start-reverse\">\
         <circle cx=\"10\" cy=\"10\" r=\"9\" fill=\"{fill}\" stroke=\"{edge}\" stroke-width=\"1\"/>\
         <path d=\"M1,10 L19,10 M10,1 L10,19\" stroke=\"{edge}\" stroke-width=\"1\"/></marker>"
    ));
}

/// Draw every relation's path first, then resolve all label positions in
/// one pass (labels the layout placed stay put) so two unrelated relations
/// whose labels would collide land apart.
pub(super) fn draw(
    svg: &mut SvgBuilder,
    relations: &[ReqRelation],
    lines: Vec<Option<Line>>,
    theme: &Theme,
) {
    let (fg, edge) = (&theme.fg, &theme.flow_edge_stroke);
    let mut label_slots: Vec<LabelSlot> = Vec::new();
    let mut rel_labels: Vec<(String, f64)> = Vec::new();
    for (rel, line) in relations.iter().zip(lines) {
        let Some((clipped, at)) = line else { continue };
        // Upstream draws only `contains` solid (crossed-circle head); every
        // other relation kind (copies/derives/satisfies/verifies/refines/
        // traces) is dashed with a thin arrowhead.
        let dashed = !matches!(rel.kind, ReqRelationKind::Contains);
        let dash_attr = if dashed {
            " stroke-dasharray=\"5 3\""
        } else {
            ""
        };
        // `contains` draws upstream's crossed-circle containment head at the
        // *container* (`from`) end — a `marker-start` — so the glyph sits on the
        // container's box edge regardless of which syntactic direction
        // (`-> contains` or `<- contains`) the parser recorded. Every other
        // relation puts a plain arrowhead at the `to` end (`marker-end`).
        let marker_attr = if rel.kind == ReqRelationKind::Contains {
            "marker-start=\"url(#req-contains)\""
        } else {
            "marker-end=\"url(#req-arrow)\""
        };
        svg.path(
            &curve_basis_path(&clipped),
            &format!(
                "fill=\"none\" stroke=\"{edge}\" stroke-width=\"1.5\"{dash_attr} {marker_attr}"
            ),
        );
        let size = label_size(rel.kind, theme.font_size);
        label_slots.push(LabelSlot {
            polyline: clipped,
            size,
            at,
        });
        rel_labels.push((angle_wrap(kind_word(rel.kind)), size.0));
    }
    let label_positions = layout_edge_labels(&label_slots);
    for ((mx, my), (label, lw)) in label_positions.into_iter().zip(&rel_labels) {
        // Upstream draws the relation label on a light-gray background patch
        // (`.relationshipLabelBox`, rgb(232,232,232) at 0.85 opacity), no
        // border/pill, that just masks the line beneath it.
        svg.rect(
            mx - lw / 2.0,
            my - 9.0,
            *lw,
            LABEL_H,
            "fill=\"#e8e8e8\" fill-opacity=\"0.85\"",
        );
        svg.text(
            mx,
            my + 3.0,
            &format!("text-anchor=\"middle\" fill=\"{fg}\" font-size=\"10\""),
            label,
        );
    }
}
