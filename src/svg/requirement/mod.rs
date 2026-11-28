//! requirementDiagram renderer. Boxes are placed by sugiyama (layered by
//! relation edges); connectors follow the routed waypoints with rect clipping.

use std::collections::HashMap;

use crate::parse::ast::FlowDirection;
use crate::parse::{RequirementDiagram, RequirementKind};
use crate::sugiyama::{layout_with, Graph, LayoutConfig, NodeId};

use super::builder::{curve_basis_points, SvgBuilder};
use super::geometry::{clip_rect_ends, fit_edges};
use super::graph_edges::EdgeSet;
use super::style::resolve_style;
use super::theme::Theme;

mod relations;

const PAD: f64 = 30.0;
const BOX_W: f64 = 220.0;
const BOX_H_HEAD: f64 = 36.0;
const ROW_H: f64 = 20.0;

struct Box {
    name: String,
    title_kind: String,
    rows: Vec<String>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// Upstream (Mermaid 11.x) title-cased type name shown inside the `<<…>>`
/// header (see [`angle_wrap`]).
fn requirement_title(kind: RequirementKind) -> &'static str {
    match kind {
        RequirementKind::Requirement => "Requirement",
        RequirementKind::Functional => "Functional Requirement",
        RequirementKind::Interface => "Interface Requirement",
        RequirementKind::Performance => "Performance Requirement",
        RequirementKind::Physical => "Physical Requirement",
        RequirementKind::DesignConstraint => "Design Constraint",
    }
}

/// Wrap a stereotype in upstream's `<<…>>` guillemet form. Angle brackets are
/// emitted as `#lt;`/`#gt;` entity codes so the inline-HTML parser doesn't
/// mistake `<Requirement>` for a tag and strip it; they decode back to `<`/`>`
/// after tag scanning.
fn angle_wrap(inner: &str) -> String {
    format!("#lt;#lt;{inner}#gt;#gt;")
}

/// Title-case the leading letter of an enum-valued field (`high` → `High`,
/// `test` → `Test`) to match upstream's display values.
fn title_value(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

pub(crate) fn render(d: &RequirementDiagram, theme: &Theme) -> String {
    let fg = &theme.fg;
    let stroke = &theme.flow_node_stroke;
    let fill = &theme.flow_node_fill;
    // Relations follow upstream's thin dark-gray edge color, not the purple
    // node stroke — `contains` circle and the plain arrowhead included.
    let edge = &theme.flow_edge_stroke;

    let mut boxes: Vec<Box> = Vec::new();

    for r in &d.requirements {
        let mut rows = Vec::new();
        if let Some(id) = &r.id {
            rows.push(format!("ID: {id}"));
        }
        if let Some(t) = &r.text {
            rows.push(format!("Text: {t}"));
        }
        if let Some(t) = &r.risk {
            rows.push(format!("Risk: {}", title_value(t)));
        }
        if let Some(t) = &r.verifymethod {
            rows.push(format!("Verification: {}", title_value(t)));
        }
        let h = BOX_H_HEAD + rows.len() as f64 * ROW_H;
        boxes.push(Box {
            name: r.name.clone(),
            title_kind: angle_wrap(requirement_title(r.kind)),
            rows,
            x: 0.0,
            y: 0.0,
            w: BOX_W,
            h,
        });
    }
    for e in &d.elements {
        let mut rows = Vec::new();
        if let Some(t) = &e.type_ {
            rows.push(format!("Type: {t}"));
        }
        if let Some(t) = &e.docref {
            rows.push(format!("Doc Ref: {t}"));
        }
        let h = BOX_H_HEAD + rows.len() as f64 * ROW_H;
        boxes.push(Box {
            name: e.name.clone(),
            title_kind: angle_wrap("Element"),
            rows,
            x: 0.0,
            y: 0.0,
            w: BOX_W,
            h,
        });
    }

    let name_to_id: HashMap<String, NodeId> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.clone(), i as NodeId))
        .collect();

    // For LR/RL the sugiyama layout still runs top-down; we swap node sizes
    // going in and transpose coordinates coming out (same trick as flowchart).
    let dir = d.direction;
    let horizontal = matches!(dir, FlowDirection::LeftRight | FlowDirection::RightLeft);

    let mut g = Graph::default();
    for (i, b) in boxes.iter().enumerate() {
        g.nodes.push(i as NodeId);
        let size = if horizontal { (b.h, b.w) } else { (b.w, b.h) };
        g.node_size.insert(i as NodeId, size);
    }
    let set = EdgeSet::new(
        &d.relations,
        |rel| Some((*name_to_id.get(&rel.from)?, *name_to_id.get(&rel.to)?)),
        |rel| Some(relations::label_size(rel.kind, theme.font_size)),
        horizontal,
    );
    g.edges = set.edges.clone();
    g.edge_label = set.labels.clone();

    let cfg = LayoutConfig {
        layer_gap: 80.0,
        node_gap: 50.0,
        ..LayoutConfig::default()
    };
    let layout = layout_with(&g, &cfg).unwrap_or_default();
    let raw_h = layout.height;

    let origin = (PAD, PAD);
    let transform = move |(sx, sy): (f64, f64)| -> (f64, f64) {
        let (tx, ty) = match dir {
            FlowDirection::TopDown => (sx, sy),
            FlowDirection::BottomTop => (sx, raw_h - sy),
            FlowDirection::LeftRight => (sy, sx),
            FlowDirection::RightLeft => (raw_h - sy, sx),
        };
        (origin.0 + tx, origin.1 + ty)
    };

    for (i, b) in boxes.iter_mut().enumerate() {
        let id = i as NodeId;
        if let Some(&pos) = layout.node_pos.get(&id) {
            let (cx, cy) = transform(pos);
            b.x = cx - b.w / 2.0;
            b.y = cy - b.h / 2.0;
        } else {
            b.x = origin.0;
            b.y = origin.1;
        }
    }

    let mut max_x: f64 = 0.0;
    let mut max_y: f64 = 0.0;
    for b in &boxes {
        if b.x + b.w > max_x {
            max_x = b.x + b.w;
        }
        if b.y + b.h > max_y {
            max_y = b.y + b.h;
        }
    }
    let by_name: HashMap<String, (f64, f64, f64, f64)> = boxes
        .iter()
        .map(|b| (b.name.clone(), (b.x, b.y, b.w, b.h)))
        .collect();
    // Each relation's clipped polyline, measured for the canvas before any
    // drawing and then drawn as is,
    // and the layout's label point on it.
    let routes = set.routes(&layout, transform);
    let mut lines: Vec<Option<relations::Line>> = d
        .relations
        .iter()
        .enumerate()
        .map(|(k, rel)| {
            let (a, b) = (by_name.get(&rel.from)?, by_name.get(&rel.to)?);
            let (ac, bc) = (
                (a.0 + a.2 / 2.0, a.1 + a.3 / 2.0),
                (b.0 + b.2 / 2.0, b.1 + b.3 / 2.0),
            );
            let raw = set.key(&layout, k).and_then(|key| routes.get(&key));
            // A self-loop keeps its own ends, on the line of its square runs.
            let pts = match raw {
                Some(raw) if rel.from == rel.to && raw.len() >= 2 => raw.clone(),
                _ => {
                    let mut pts = vec![ac];
                    if let Some(raw) = raw {
                        pts.extend(&raw[1..raw.len().saturating_sub(1)]);
                    }
                    pts.push(bc);
                    pts
                }
            };
            let at = set.label_at(&layout, k, &pts);
            Some((clip_rect_ends(&pts, (a.2, a.3), (b.2, b.3)), at))
        })
        .collect();
    // Placed labels count too: a self-loop's label sits past every box.
    let placed = d.relations.iter().zip(&lines).filter_map(|(rel, l)| {
        let ((x, y), (w, h)) = (
            l.as_ref()?.1?,
            relations::label_size(rel.kind, theme.font_size),
        );
        Some([(x - w / 2.0, y - h / 2.0), (x + w / 2.0, y + h / 2.0)])
    });
    let ((dx, dy), (width, height)) = fit_edges(
        lines
            .iter()
            .flatten()
            .flat_map(|l| curve_basis_points(&l.0))
            .chain(placed.flatten()),
        ((max_x + PAD).max(300.0), (max_y + PAD).max(120.0)),
        PAD,
    );
    for (line, at) in lines.iter_mut().flatten() {
        for p in line.iter_mut().chain(at.iter_mut()) {
            p.0 += dx;
            p.1 += dy;
        }
    }
    for b in &mut boxes {
        b.x += dx;
        b.y += dy;
    }

    let mut svg = SvgBuilder::new(width, height).theme(theme);
    relations::define_markers(&mut svg, edge, fill);
    relations::draw(&mut svg, &d.relations, lines, theme);

    let no_classes: Vec<String> = Vec::new();
    let no_style = crate::parse::ast::Style::new();
    for b in &boxes {
        let classes = d.node_classes.get(&b.name).unwrap_or(&no_classes);
        let inline = d.node_styles.get(&b.name).unwrap_or(&no_style);
        let rs = resolve_style(&d.class_defs, classes, inline);
        let box_stroke = rs.stroke_or(stroke).to_string();
        let text_fill = rs.label_fill(fg).to_string();
        svg.rect(b.x, b.y, b.w, b.h, &rs.shape_attrs(fill, stroke, "1.5"));
        svg.text(
            b.x + b.w / 2.0,
            b.y + 16.0,
            &format!("text-anchor=\"middle\" fill=\"{text_fill}\" font-size=\"11\""),
            &b.title_kind,
        );
        svg.text(
            b.x + b.w / 2.0,
            b.y + 30.0,
            &format!(
                "text-anchor=\"middle\" fill=\"{text_fill}\" font-size=\"13\" font-weight=\"bold\""
            ),
            &b.name,
        );
        svg.line(
            b.x,
            b.y + BOX_H_HEAD,
            b.x + b.w,
            b.y + BOX_H_HEAD,
            &format!("stroke=\"{box_stroke}\" stroke-width=\"1\""),
        );
        for (i, line) in b.rows.iter().enumerate() {
            let ry = b.y + BOX_H_HEAD + i as f64 * ROW_H + 14.0;
            svg.text(
                b.x + 8.0,
                ry,
                &format!("fill=\"{text_fill}\" font-size=\"11\""),
                &truncate(line, 34),
            );
        }
    }

    svg.finish()
}

fn truncate(s: &str, n: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= n {
        s.to_string()
    } else {
        let mut out: String = chars[..n.saturating_sub(1)].iter().collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests;
