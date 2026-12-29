//! QR codes as SVG markup inside the page, drawn on the server, so the page
//! needs no script and no image request to show one.

use std::fmt::Write;

use fast_qr::{ECL, QRBuilder};

/// The light modules a scanner needs around the code, by the standard.
const QUIET_ZONE: usize = 4;

/// `text` as an SVG QR code that a screen reader calls `label`, or `None`
/// when it is longer than a QR code holds. Each row's dark modules are one
/// rectangle per run, which keeps the markup small. The page's stylesheet
/// colors it, dark on light in either scheme, since not every scanner
/// reads a code inverted.
pub(crate) fn svg(text: &str, label: &'static str) -> Option<String> {
    let code = QRBuilder::new(text).ecl(ECL::M).build().ok()?;
    let mut path = String::new();
    for y in 0..code.size {
        let row = &code[y];
        let mut x = 0;
        while x < code.size {
            let run = row[x..].iter().take_while(|module| module.value()).count();
            if run > 0 {
                let (left, top) = (x + QUIET_ZONE, y + QUIET_ZONE);
                // Writing to a String does not fail.
                let _ = write!(path, "M{left} {top}h{run}v1h-{run}z");
            }
            x += run.max(1);
        }
    }
    let side = code.size + 2 * QUIET_ZONE;
    Some(format!(
        r#"<svg class="qr" viewBox="0 0 {side} {side}" role="img" aria-label="{label}" shape-rendering="crispEdges"><rect width="{side}" height="{side}"/><path d="{path}"/></svg>"#
    ))
}

#[cfg(test)]
pub(crate) mod testing {
    /// What the page's QR code says, read back from its SVG: each `h` in the
    /// path is a run of dark modules, which this paints into a bitmap for a
    /// decoder to read as a camera's picture would be read.
    pub(crate) fn scanned(page: &str) -> String {
        let start = page.find(r#"<svg class="qr""#).unwrap();
        let svg = &page[start..start + page[start..].find("</svg>").unwrap()];
        let view_box = svg.split("viewBox=\"0 0 ").nth(1).unwrap();
        let size: usize = view_box.split(' ').next().unwrap().parse().unwrap();
        let path = svg
            .split(" d=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let mut dark = vec![false; size * size];
        for run in path.split('M').filter(|run| !run.is_empty()) {
            let (at, rest) = run.split_once('h').unwrap();
            let (x, y) = at.split_once(' ').unwrap();
            let (x, y): (usize, usize) = (x.parse().unwrap(), y.parse().unwrap());
            let length: usize = rest.split('v').next().unwrap().parse().unwrap();
            dark[y * size + x..y * size + x + length].fill(true);
        }
        let scale = 4;
        let mut image =
            rqrr::PreparedImage::prepare_from_bitmap(size * scale, size * scale, |x, y| {
                dark[(y / scale) * size + x / scale]
            });
        let grids = image.detect_grids();
        assert_eq!(grids.len(), 1);
        grids[0].decode().unwrap().1
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn text_longer_than_a_code_holds_has_no_code() {
        assert_eq!(super::svg(&"a".repeat(3000), "Too long"), None);
    }
}
