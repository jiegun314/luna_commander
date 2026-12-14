use super::{
    BINARY_SAMPLE_BYTES, HEX_DUMP_BYTES, PreviewContent, format_hex_dump, is_likely_binary,
    truncate_utf8_boundary,
};
use std::fs::File;
use std::io::Read;
use std::path::Path;

/// Returns `true` if `path` has a Markdown file extension.
pub fn is_supported_markdown_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown")
}

/// Safely loads a bounded Markdown preview of `path`.
pub fn load_markdown_preview(
    path: &Path,
    total_bytes: u64,
    max_bytes: usize,
    max_lines: usize,
) -> PreviewContent {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            return PreviewContent::Error(format!("Cannot open '{}': {e}", path.display()));
        }
    };

    let read_cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity(max_bytes.min(64 * 1024));
    if let Err(e) = file.take(read_cap).read_to_end(&mut buf) {
        return PreviewContent::Error(format!("Read error on '{}': {e}", path.display()));
    }

    let truncated_by_bytes = buf.len() > max_bytes || total_bytes > max_bytes as u64;
    if buf.len() > max_bytes {
        truncate_utf8_boundary(&mut buf, max_bytes);
    }

    if is_likely_binary(&buf[..buf.len().min(BINARY_SAMPLE_BYTES)]) {
        let hex = format_hex_dump(&buf[..buf.len().min(HEX_DUMP_BYTES)]);
        return PreviewContent::Binary {
            file_size: total_bytes,
            header_hex_dump: hex,
        };
    }

    let normalized = String::from_utf8_lossy(&buf).replace("\r\n", "\n");
    let mut lines = Vec::new();
    let mut truncated_by_lines = false;
    for (idx, line) in normalized.split('\n').enumerate() {
        if idx >= max_lines {
            truncated_by_lines = true;
            break;
        }
        lines.push(line.to_string());
    }

    let line_count = lines.len();
    let raw = lines.join("\n");
    PreviewContent::Markdown {
        raw,
        lines,
        truncated: truncated_by_bytes || truncated_by_lines,
        total_bytes,
        line_count,
        base_dir: path.parent().map(Path::to_path_buf),
    }
}
