//! Reads the small subset of OpenCV's YAML dialect used by `camparam.yaml`:
//! top-level text values and numeric matrices.

use std::collections::BTreeMap;

use crate::CalibrationError;

#[derive(Debug, Default)]
pub(crate) struct Document {
    pub texts: BTreeMap<String, String>,
    pub matrices: BTreeMap<String, Matrix>,
}

#[derive(Debug)]
pub(crate) struct Matrix {
    pub rows: usize,
    pub cols: usize,
    pub data: Vec<f64>,
}

pub(crate) fn parse(text: &str) -> Result<Document, CalibrationError> {
    let mut document = Document::default();
    let mut lines = text.lines().enumerate().peekable();

    while let Some((index, line)) = lines.next() {
        let error = |problem| CalibrationError::Syntax {
            line: index + 1,
            problem,
        };
        if line.trim().is_empty() || line.starts_with(['%', '#']) || line.starts_with("---") {
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            return Err(error("unexpected indentation"));
        }
        let (key, value) = line
            .split_once(':')
            .ok_or(error("expected \"name: value\""))?;
        let value = value.trim();
        if value != "!!opencv-matrix" {
            let value = value.trim_matches('"').to_owned();
            document.texts.insert(key.to_owned(), value);
            continue;
        }

        let mut block = String::new();
        while let Some((_, next)) = lines.next_if(|(_, l)| l.starts_with(char::is_whitespace)) {
            block.push_str(next.trim());
            block.push('\n');
        }
        let matrix = parse_matrix(&block).ok_or(error("invalid matrix"))?;
        document.matrices.insert(key.to_owned(), matrix);
    }
    Ok(document)
}

fn parse_matrix(block: &str) -> Option<Matrix> {
    let field = |name: &str| {
        block
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
            .map(str::trim)
    };
    let rows: usize = field("rows")?.parse().ok()?;
    let cols: usize = field("cols")?.parse().ok()?;
    let (_, data) = block.split_once("data:")?;
    let data = data.trim().strip_prefix('[')?.strip_suffix(']')?;
    let data: Vec<f64> = data
        .split(',')
        .map(|n| n.trim().parse().ok().filter(|v: &f64| v.is_finite()))
        .collect::<Option<_>>()?;
    (data.len() == rows.checked_mul(cols)?).then_some(Matrix { rows, cols, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_text_and_multi_line_matrices() {
        let text = "%YAML:1.0\n---\nwidth: \"1600\"\nM: !!opencv-matrix\n   rows: 2\n   \
                    cols: 2\n   dt: d\n   data: [ 1., -2.5e-01,\n       0., 3.0e+03 ]\nafter: \"x\"\n";
        let document = parse(text).unwrap();
        assert_eq!(document.texts["width"], "1600");
        assert_eq!(document.texts["after"], "x");
        assert_eq!(document.matrices["M"].data, [1.0, -0.25, 0.0, 3000.0]);
    }

    #[test]
    fn rejects_damaged_matrices() {
        for data in [
            "[ 1., 2. ]",
            "[ 1., 2., 3., x ]",
            "[ 1., 2., 3., nan ]",
            "[ 1., 2., 3., 4.",
        ] {
            let text = format!("M: !!opencv-matrix\n   rows: 2\n   cols: 2\n   data: {data}\n");
            assert!(parse(&text).is_err(), "{data}");
        }
    }
}
