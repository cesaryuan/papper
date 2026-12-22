//! Write embedded Word objects with a separate preview. MathType uses OLE binary
//! parts while Visio drawings remain complete, independently editable VSDX packages.

use super::package::Package;
use super::xml::Element;
use anyhow::Result;
use serde::Deserialize;
use std::io::{Cursor, Read};
use std::path::Path;

const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MARKER: &str = "PAPPER_VISIO:";

/// Keep geometry per occurrence, even when several pictures share one staged file.
#[derive(Deserialize)]
struct VisioMarker {
    key: String,
    title: String,
    original: Option<[String; 2]>,
}

/// Only a complete pair of positive physical lengths can describe the original OLE object.
fn original_twips(dimensions: [String; 2]) -> Option<[i32; 2]> {
    let [width, height] = dimensions.map(|s| {
        let value = super::formatting::length_twips(&s.into()).ok()?;
        i32::try_from(value).ok().filter(|&v| v > 0)
    });
    Some([width?, height?])
}

/// Append a package relationship using the parent's namespace qualification.
pub(super) fn relationship(root: &mut Element, id: &str, kind: &str, target: &str) {
    let name = root
        .name
        .rsplit_once(':')
        .map(|(prefix, _)| format!("{prefix}:Relationship"))
        .unwrap_or("Relationship".into());
    root.push(Element::with_attrs(
        &name,
        &[
            ("Id", id),
            ("Type", &format!("{R}/{kind}")),
            ("Target", target),
        ],
    ));
}

/// Add a part-specific Override when an existing Default extension belongs to another type.
pub(super) fn content_type_override(root: &mut Element, part_name: &str, content: &str) {
    if let Some(item) = root.elements_mut().find(|element| {
        element.name.ends_with("Override") && element.attr("PartName") == Some(part_name)
    }) {
        item.set("ContentType", content);
        return;
    }
    let name = root
        .name
        .rsplit_once(':')
        .map(|(prefix, _)| format!("{prefix}:Override"))
        .unwrap_or("Override".into());
    root.push(Element::with_attrs(
        &name,
        &[("PartName", part_name), ("ContentType", content)],
    ));
}

/// Create the VML picture and OLE association shared by equations and Visio drawings.
pub(super) fn object(
    program: &str,
    image_rid: &str,
    ole_rid: &str,
    shape_id: &str,
    object_id: &str,
    (width, height): (f64, f64),
    title: &str,
) -> Element {
    let mut object = Element::with_attrs("w:object", &[("w14:anchorId", "5FA61A83")]);
    object.set(
        "w:dxaOrig",
        ((width * 20.0).round_ties_even() as i64).max(1),
    );
    object.set(
        "w:dyaOrig",
        ((height * 20.0).round_ties_even() as i64).max(1),
    );
    let mut shape_type = Element::with_attrs(
        "v:shapetype",
        &[
            ("id", "_x0000_t75"),
            ("coordsize", "21600,21600"),
            ("o:spt", "75"),
            ("o:preferrelative", "t"),
            ("path", "m@4@5l@4@11@9@11@9@5xe"),
            ("filled", "f"),
            ("stroked", "f"),
        ],
    );
    shape_type.push(Element::with_attrs("v:stroke", &[("joinstyle", "miter")]));
    let mut formulas = Element::new("v:formulas");
    for formula in [
        "if lineDrawn pixelLineWidth 0",
        "sum @0 1 0",
        "sum 0 0 @1",
        "prod @2 1 2",
        "prod @3 21600 pixelWidth",
        "prod @3 21600 pixelHeight",
        "sum @0 0 1",
        "prod @6 1 2",
        "prod @7 21600 pixelWidth",
        "sum @8 21600 0",
        "prod @7 21600 pixelHeight",
        "sum @10 21600 0",
    ] {
        formulas.push(Element::with_attrs("v:f", &[("eqn", formula)]));
    }
    shape_type.push(formulas);
    shape_type.push(Element::with_attrs(
        "v:path",
        &[
            ("o:extrusionok", "f"),
            ("gradientshapeok", "t"),
            ("o:connecttype", "rect"),
        ],
    ));
    shape_type.push(Element::with_attrs(
        "o:lock",
        &[("v:ext", "edit"), ("aspectratio", "t")],
    ));
    object.push(shape_type);
    let point = |value: f64| {
        format!("{value:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
            + "pt"
    };
    let style = format!("width:{};height:{}", point(width), point(height));
    let mut shape = Element::with_attrs(
        "v:shape",
        &[
            ("id", shape_id),
            ("type", "#_x0000_t75"),
            ("style", &style),
            ("o:ole", ""),
        ],
    );
    shape.push(Element::with_attrs(
        "v:imagedata",
        &[("r:id", image_rid), ("o:title", title)],
    ));
    object.push(shape);
    object.push(Element::with_attrs(
        "o:OLEObject",
        &[
            ("Type", "Embed"),
            ("ProgID", program),
            ("ShapeID", shape_id),
            ("DrawAspect", "Content"),
            ("ObjectID", object_id),
            ("r:id", ole_rid),
        ],
    ));
    object
}

/// Estimate the unscaled page for older Markdown that only retained the preview size.
fn visio_page_twips(archive: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Option<[i32; 2]> {
    let mut xml = String::new();
    archive
        .by_name("visio/pages/pages.xml")
        .ok()?
        .read_to_string(&mut xml)
        .ok()?;
    let pages = roxmltree::Document::parse(&xml).ok()?;
    let page = pages.root_element().children().find(|node| {
        node.has_tag_name("Page") && !matches!(node.attribute("Background"), Some("1" | "true"))
    })?;
    let sheet = page
        .children()
        .find(|node| node.has_tag_name("PageSheet"))?;
    let cell = |name: &str| {
        sheet
            .children()
            .find(|node| node.has_tag_name("Cell") && node.attribute("N") == Some(name))?
            .attribute("V")?
            .parse::<f64>()
            .ok()
    };
    // Visio stores lengths in inches even when the page displays metric units.
    let scale = cell("PageScale").unwrap_or(1.) / cell("DrawingScale").unwrap_or(1.);
    let [width, height] = ["PageWidth", "PageHeight"].map(|name| {
        let twips = (cell(name)? * scale * 1440.).round();
        // Refreshed Visio objects include approximately one point around each page edge.
        (1.0..=f64::from(i32::MAX - 40))
            .contains(&twips)
            .then(|| twips as i32 + 40)
    });
    Some([width?, height?])
}

/// The embedded package can be valid even when its page dimensions are unknown.
struct VisioSource {
    bytes: Vec<u8>,
    original: Option<[i32; 2]>,
}

/// Reject non-Visio packages and prefer Word's exact measurements over page estimates.
fn visio_source(bytes: Vec<u8>, original: Option<[String; 2]>) -> Option<VisioSource> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).ok()?;
    archive.index_for_name("visio/document.xml")?;
    archive.index_for_name("[Content_Types].xml")?;
    let original = original
        .and_then(original_twips)
        .or_else(|| visio_page_twips(&mut archive));
    Some(VisioSource { bytes, original })
}

/// Word rounds OLE scale to thousandths. Step down if rounding would widen the preview.
fn visio_display(width: f64, height: f64, original: Option<[i32; 2]>) -> (f64, f64) {
    if let Some([x, _]) = original {
        let step = f64::from(x) / 20_000.;
        let scale = width / step;
        // Ignore changes below a single twip to avoid shrinking an already fitting object.
        if scale >= 1. && scale.round() * step >= width + 0.05 {
            let fitted = scale.floor() * step;
            return (fitted, height * fitted / width);
        }
    }
    (width, height)
}

/// Replace only marked inline drawings. Keep the picture if its source is missing or damaged.
pub(super) fn embed_visio(package: &mut Package, input: &Path) -> Result<bool> {
    if !package
        .entries
        .get("word/document.xml")
        .is_some_and(|data| String::from_utf8_lossy(data).contains(MARKER))
    {
        return Ok(false);
    }
    let mut document = package.xml("word/document.xml")?;
    let mut rels = package.xml("word/_rels/document.xml.rels")?;
    let mut types = package.xml("[Content_Types].xml")?;
    let mut serial = 0;
    let mut changed = false;
    document.visit_mut(&mut |drawing| {
        if drawing.name != "w:drawing" {
            return;
        }
        let Some(inline) = drawing.child("wp:inline") else {
            return;
        };
        let Some(VisioMarker {
            key,
            title,
            original,
        }) = inline
            .child("wp:docPr")
            .and_then(|p| p.attr("title"))
            .and_then(|s| s.strip_prefix(MARKER))
            .and_then(|s| serde_json::from_str(s).ok())
        else {
            return;
        };
        if key.len() != 40 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return;
        }
        let mut preview = None;
        inline.visit(&mut |node| {
            if node.name == "a:blip" {
                preview = node.attr("r:embed").map(str::to_owned);
            }
        });
        let dimension = |axis: &str| {
            inline
                .child("wp:extent")?
                .attr(axis)?
                .parse::<u64>()
                .ok()
                .map(|emu| emu as f64 / 12700.)
        };
        let mut staged = input.as_os_str().to_owned();
        staged.push(format!(".{key}.vsdx"));
        let source = std::fs::read(staged)
            .ok()
            .and_then(|bytes| visio_source(bytes, original));
        changed = true;
        let (Some(image), Some(width), Some(height), Some(VisioSource { bytes, original })) =
            (preview, dimension("cx"), dimension("cy"), source)
        else {
            eprintln!("[WARN] Cannot embed Visio drawing, keeping the preview");
            drawing.visit_mut(&mut |node| {
                if node.attr("title").is_some_and(|t| t.starts_with(MARKER)) {
                    if title.is_empty() {
                        node.attrs.remove("title");
                    } else {
                        node.set("title", &title);
                    }
                }
            });
            return;
        };
        let (rid, part) = loop {
            serial += 1;
            let rid = format!("rIdVisio{serial}");
            let part = format!("word/embeddings/visio-{serial}.vsdx");
            if !package.entries.contains_key(&part)
                && !rels.elements().any(|r| r.attr("Id") == Some(rid.as_str()))
            {
                break (rid, part);
            }
        };
        // Keep identities separate from the numeric IDs generated later for MathType.
        *drawing = object(
            "Visio.Drawing.15",
            &image,
            &rid,
            &format!("PapperVisio{serial}"),
            &format!("_{}", 1700000000 + serial),
            visio_display(width, height, original),
            &title,
        );
        // Reusing the preview dimensions here tells Word to reload the drawing at 100%.
        if let Some([width, height]) = original {
            drawing.set("w:dxaOrig", width);
            drawing.set("w:dyaOrig", height);
        }
        drawing.attrs.remove("w14:anchorId");
        relationship(&mut rels, &rid, "package", &part[5..]);
        content_type_override(
            &mut types,
            &format!("/{part}"),
            "application/vnd.ms-visio.drawing",
        );
        package.entries.insert(part, bytes);
    });
    if serial > 0 {
        document.set("xmlns:v", "urn:schemas-microsoft-com:vml");
        document.set("xmlns:o", "urn:schemas-microsoft-com:office:office");
        package.set_xml("word/_rels/document.xml.rels", &rels);
        package.set_xml("[Content_Types].xml", &types);
    }
    if changed {
        package.set_xml("word/document.xml", &document);
    }
    Ok(changed)
}
