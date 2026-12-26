use super::PreviewContent;
use std::path::Path;

/// Returns `true` if `path` has a `.pdf` extension (case-insensitive).
pub fn is_supported_pdf_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Loads a bounded preview of page `page` (1-based) of the PDF at `path`.
pub fn load_pdf_preview(
    path: &Path,
    file_size: u64,
    page: usize,
    max_dimension: u32,
) -> PreviewContent {
    let clamped_max = max_dimension.clamp(256, 2_048);
    let requested_page = page.max(1);

    #[cfg(target_os = "macos")]
    {
        load_pdf_preview_macos(path, file_size, requested_page, clamped_max)
    }

    #[cfg(not(target_os = "macos"))]
    {
        load_pdf_preview_fallback(path, file_size, requested_page, clamped_max)
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::super::MAX_DECODED_IMAGE_ALLOC_BYTES;
    use super::PreviewContent;
    use std::ffi::c_void;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    type CFIndex = isize;
    type CGFloat = f64;
    type CFURLRef = *const c_void;
    type CGPDFDocumentRef = *mut c_void;
    type CGPDFPageRef = *mut c_void;
    type CGColorSpaceRef = *mut c_void;
    type CGContextRef = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGPoint {
        x: CGFloat,
        y: CGFloat,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGSize {
        width: CGFloat,
        height: CGFloat,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    const K_CG_PDF_MEDIA_BOX: i32 = 0;
    const K_CG_PDF_CROP_BOX: i32 = 1;
    // kCGImageAlphaPremultipliedLast (1) | kCGBitmapByteOrder32Big (4 << 12) => RGBA8888
    const K_CG_BITMAP_INFO_RGBA: u32 = 1 | (4 << 12);

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(
            allocator: *const c_void,
            buffer: *const u8,
            buf_len: CFIndex,
            is_directory: bool,
        ) -> CFURLRef;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPDFDocumentCreateWithURL(url: CFURLRef) -> CGPDFDocumentRef;
        fn CGPDFDocumentRelease(document: CGPDFDocumentRef);
        fn CGPDFDocumentGetNumberOfPages(document: CGPDFDocumentRef) -> usize;
        fn CGPDFDocumentGetPage(document: CGPDFDocumentRef, page_number: usize) -> CGPDFPageRef;
        fn CGPDFPageGetBoxRect(page: CGPDFPageRef, box_type: i32) -> CGRect;
        fn CGPDFPageGetRotationAngle(page: CGPDFPageRef) -> i32;
        fn CGColorSpaceCreateDeviceRGB() -> CGColorSpaceRef;
        fn CGColorSpaceRelease(space: CGColorSpaceRef);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: CGColorSpaceRef,
            bitmap_info: u32,
        ) -> CGContextRef;
        fn CGContextRelease(c: CGContextRef);
        fn CGContextSetRGBFillColor(c: CGContextRef, r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat);
        fn CGContextFillRect(c: CGContextRef, rect: CGRect);
        fn CGContextTranslateCTM(c: CGContextRef, tx: CGFloat, ty: CGFloat);
        fn CGContextScaleCTM(c: CGContextRef, sx: CGFloat, sy: CGFloat);
        fn CGContextRotateCTM(c: CGContextRef, angle: CGFloat);
        fn CGContextDrawPDFPage(c: CGContextRef, page: CGPDFPageRef);
    }

    struct CfUrlGuard(CFURLRef);
    impl Drop for CfUrlGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    struct PdfDocGuard(CGPDFDocumentRef);
    impl Drop for PdfDocGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CGPDFDocumentRelease(self.0) };
            }
        }
    }

    struct ColorSpaceGuard(CGColorSpaceRef);
    impl Drop for ColorSpaceGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CGColorSpaceRelease(self.0) };
            }
        }
    }

    struct CgContextGuard(CGContextRef);
    impl Drop for CgContextGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CGContextRelease(self.0) };
            }
        }
    }

    pub fn load_pdf_preview_macos(
        path: &Path,
        file_size: u64,
        requested_page: usize,
        max_dimension: u32,
    ) -> PreviewContent {
        let bytes = path.as_os_str().as_bytes();
        let url_raw = unsafe {
            CFURLCreateFromFileSystemRepresentation(
                std::ptr::null(),
                bytes.as_ptr(),
                bytes.len() as CFIndex,
                false,
            )
        };
        if url_raw.is_null() {
            return PreviewContent::Error(format!("无法创建 PDF 路径引用: {}", path.display()));
        }
        let _url = CfUrlGuard(url_raw);

        let doc_raw = unsafe { CGPDFDocumentCreateWithURL(url_raw) };
        if doc_raw.is_null() {
            return PreviewContent::Error(format!("无法解析 PDF 文件: {}", path.display()));
        }
        let _doc = PdfDocGuard(doc_raw);

        let page_count = unsafe { CGPDFDocumentGetNumberOfPages(doc_raw) };
        if page_count == 0 {
            return PreviewContent::Error("PDF 文件不包含任何页面（可能已损坏或需要密码）".to_string());
        }

        let current_page = requested_page.clamp(1, page_count);
        let page = unsafe { CGPDFDocumentGetPage(doc_raw, current_page) };
        if page.is_null() {
            return PreviewContent::Error(format!("无法读取 PDF 第 {current_page} 页"));
        }

        let crop_box = unsafe { CGPDFPageGetBoxRect(page, K_CG_PDF_CROP_BOX) };
        let media_box = unsafe { CGPDFPageGetBoxRect(page, K_CG_PDF_MEDIA_BOX) };
        let page_box = if crop_box.size.width > 1.0 && crop_box.size.height > 1.0 {
            crop_box
        } else {
            media_box
        };
        if page_box.size.width <= 0.0 || page_box.size.height <= 0.0 {
            return PreviewContent::Error("PDF 页面尺寸无效".to_string());
        }

        let rot = unsafe { CGPDFPageGetRotationAngle(page) }.rem_euclid(360);
        let (eff_w_pt, eff_h_pt) = if rot == 90 || rot == 270 {
            (page_box.size.height, page_box.size.width)
        } else {
            (page_box.size.width, page_box.size.height)
        };

        let longest_pt = eff_w_pt.max(eff_h_pt).max(1.0);
        // Render at up to max_dimension on longest edge (and cap upscaling for tiny pages)
        let scale = (max_dimension as f64 / longest_pt).clamp(0.1, 4.0);
        let out_w = (eff_w_pt * scale).round().clamp(1.0, max_dimension as f64) as u32;
        let out_h = (eff_h_pt * scale).round().clamp(1.0, max_dimension as f64) as u32;

        let alloc_bytes = (out_w as u64) * (out_h as u64) * 4;
        if alloc_bytes > MAX_DECODED_IMAGE_ALLOC_BYTES {
            return PreviewContent::Error("PDF 页面渲染内存超出安全上限".to_string());
        }

        let mut rgba = vec![255u8; alloc_bytes as usize];
        let color_space_raw = unsafe { CGColorSpaceCreateDeviceRGB() };
        if color_space_raw.is_null() {
            return PreviewContent::Error("无法初始化 CoreGraphics 色彩空间".to_string());
        }
        let _cs = ColorSpaceGuard(color_space_raw);

        let bytes_per_row = (out_w as usize) * 4;
        let ctx_raw = unsafe {
            CGBitmapContextCreate(
                rgba.as_mut_ptr() as *mut c_void,
                out_w as usize,
                out_h as usize,
                8,
                bytes_per_row,
                color_space_raw,
                K_CG_BITMAP_INFO_RGBA,
            )
        };
        if ctx_raw.is_null() {
            return PreviewContent::Error("无法创建 PDF 渲染上下文".to_string());
        }
        let _ctx = CgContextGuard(ctx_raw);

        unsafe {
            // Paint crisp opaque white sheet background
            CGContextSetRGBFillColor(ctx_raw, 1.0, 1.0, 1.0, 1.0);
            CGContextFillRect(
                ctx_raw,
                CGRect {
                    origin: CGPoint { x: 0.0, y: 0.0 },
                    size: CGSize {
                        width: out_w as f64,
                        height: out_h as f64,
                    },
                },
            );

            // Apply scale and PDF page rotation transform
            let sx = out_w as f64 / eff_w_pt;
            let sy = out_h as f64 / eff_h_pt;
            CGContextScaleCTM(ctx_raw, sx, sy);
            match rot {
                90 => {
                    CGContextTranslateCTM(ctx_raw, 0.0, page_box.size.width);
                    CGContextRotateCTM(ctx_raw, -std::f64::consts::FRAC_PI_2);
                }
                180 => {
                    CGContextTranslateCTM(ctx_raw, page_box.size.width, page_box.size.height);
                    CGContextRotateCTM(ctx_raw, std::f64::consts::PI);
                }
                270 => {
                    CGContextTranslateCTM(ctx_raw, page_box.size.height, 0.0);
                    CGContextRotateCTM(ctx_raw, std::f64::consts::FRAC_PI_2);
                }
                _ => {}
            }
            CGContextTranslateCTM(ctx_raw, -page_box.origin.x, -page_box.origin.y);
            CGContextDrawPDFPage(ctx_raw, page);
        }

        PreviewContent::Pdf {
            file_size,
            page: current_page,
            page_count,
            width: out_w,
            height: out_h,
            page_width_pt: eff_w_pt.round().max(1.0) as u32,
            page_height_pt: eff_h_pt.round().max(1.0) as u32,
            rgba,
            note: None,
        }
    }
}

#[cfg(target_os = "macos")]
use macos::load_pdf_preview_macos;

#[cfg(not(target_os = "macos"))]
struct PdfStageTempDir(std::path::PathBuf);

#[cfg(not(target_os = "macos"))]
impl PdfStageTempDir {
    fn create() -> std::io::Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "luna_pdf_stage_{}_{}",
            std::process::id(),
            nanos
        ));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

#[cfg(not(target_os = "macos"))]
impl Drop for PdfStageTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(not(target_os = "macos"))]
fn load_pdf_preview_fallback(
    path: &Path,
    file_size: u64,
    requested_page: usize,
    max_dimension: u32,
) -> PreviewContent {
    use std::process::Command;

    let mut page_count = probe_pdf_page_count_pdfinfo(path).unwrap_or(0);
    let target_page = if page_count > 0 {
        requested_page.clamp(1, page_count)
    } else {
        requested_page
    };

    let Ok(tmp_dir) = PdfStageTempDir::create() else {
        return PreviewContent::Pdf {
            file_size,
            page: target_page,
            page_count,
            width: 0,
            height: 0,
            page_width_pt: 0,
            page_height_pt: 0,
            rgba: Vec::new(),
            note: Some("无法创建临时目录进行 PDF 渲染".to_string()),
        };
    };

    let prefix = tmp_dir.path().join("page");
    let mut cmd = Command::new("pdftoppm");
    cmd.args([
        "-png",
        "-singlefile",
        "-f",
        &target_page.to_string(),
        "-l",
        &target_page.to_string(),
        "-scale-to",
        &max_dimension.to_string(),
    ])
    .arg(path)
    .arg(&prefix);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    match cmd.output() {
        Ok(output) if output.status.success() => {
            let png_path = tmp_dir.path().join("page.png");
            match image::open(&png_path) {
                Ok(img) => {
                    let rgba_img = img.to_rgba8();
                    let (w, h) = rgba_img.dimensions();
                    if page_count == 0 {
                        page_count = target_page;
                    }
                    PreviewContent::Pdf {
                        file_size,
                        page: target_page,
                        page_count,
                        width: w,
                        height: h,
                        page_width_pt: w,
                        page_height_pt: h,
                        rgba: rgba_img.into_raw(),
                        note: None,
                    }
                }
                Err(e) => PreviewContent::Error(format!("无法解码 PDF 渲染结果: {e}")),
            }
        }
        _ => PreviewContent::Pdf {
            file_size,
            page: target_page,
            page_count,
            width: 0,
            height: 0,
            page_width_pt: 0,
            page_height_pt: 0,
            rgba: Vec::new(),
            note: Some("当前系统未检测到 pdftoppm，可安装 Poppler 后内嵌预览或点击上方「打开」使用系统默认阅读器查看。".to_string()),
        },
    }
}

#[cfg(not(target_os = "macos"))]
fn probe_pdf_page_count_pdfinfo(path: &Path) -> Option<usize> {
    let mut cmd = std::process::Command::new("pdfinfo");
    cmd.arg(path);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Pages:") {
            return rest.trim().parse::<usize>().ok();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_two_page_pdf() -> Vec<u8> {
        let objects = [
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n",
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] >>\nendobj\n",
            "4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 200] >>\nendobj\n",
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for obj in &objects {
            offsets.push(out.len());
            out.extend_from_slice(obj.as_bytes());
        }
        let xref_offset = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    #[test]
    fn supported_pdf_extension_is_case_insensitive() {
        assert!(is_supported_pdf_extension(Path::new("report.pdf")));
        assert!(is_supported_pdf_extension(Path::new("/tmp/文档.PDF")));
        assert!(!is_supported_pdf_extension(Path::new("notes.md")));
        assert!(!is_supported_pdf_extension(Path::new("pdf")));
    }

    #[test]
    fn corrupt_pdf_returns_error_or_fallback_without_panic() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("broken.pdf");
        std::fs::write(&path, b"not a valid pdf file").unwrap();
        let content = load_pdf_preview(&path, 20, 1, 640);
        match content {
            PreviewContent::Error(_) | PreviewContent::Pdf { .. } => {}
            other => panic!("unexpected content for broken pdf: {other:?}"),
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_renders_two_page_pdf_and_clamps_page_bounds() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("sample_中文.pdf");
        let bytes = minimal_two_page_pdf();
        std::fs::write(&path, &bytes).unwrap();

        match load_pdf_preview(&path, bytes.len() as u64, 1, 600) {
            PreviewContent::Pdf {
                page,
                page_count,
                width,
                height,
                page_width_pt,
                page_height_pt,
                rgba,
                ..
            } => {
                assert_eq!(page, 1);
                assert_eq!(page_count, 2);
                assert_eq!((page_width_pt, page_height_pt), (200, 300));
                assert!(width > 0 && height > 0 && height > width);
                assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);
            }
            other => panic!("expected Pdf preview, got {other:?}"),
        }

        // Requesting page 99 clamps cleanly to page 2 (landscape 400x200)
        match load_pdf_preview(&path, bytes.len() as u64, 99, 600) {
            PreviewContent::Pdf {
                page,
                page_count,
                page_width_pt,
                page_height_pt,
                width,
                height,
                ..
            } => {
                assert_eq!(page, 2);
                assert_eq!(page_count, 2);
                assert_eq!((page_width_pt, page_height_pt), (400, 200));
                assert!(width > height);
            }
            other => panic!("expected Pdf preview for page 2, got {other:?}"),
        }
    }
}
