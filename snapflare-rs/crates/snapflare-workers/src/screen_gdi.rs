//! Windows: part of the screen read with GDI straight into memory, row by
//! row. One blit into a bitmap whose pixels are ours, where `xcap` blits into
//! one of the card's, has it copied out, and hands back another copy.

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
};
use windows::core::{Error, Result};

/// The whole screen's device context.
pub struct Screen(HDC);

impl Screen {
    pub fn open() -> Result<Screen> {
        // SAFETY: a plain request; released on drop.
        let dc = unsafe { GetDC(None) };
        if dc.is_invalid() { return Err(Error::from_thread()); }
        Ok(Screen(dc))
    }

    /// The rectangle `(x, y, w, h)` of the screen (virtual-screen pixels),
    /// each row handed to `row` with its number, its pixels `0x__RRGGBB`.
    pub fn read(&self, rect: (i32, i32, u32, u32), row: impl FnMut(usize, &[u32])) -> Result<()> {
        // SAFETY: the screen's context is held until `self` drops.
        unsafe { read(self.0, rect, row) }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // SAFETY: the context `open` was given.
        unsafe { ReleaseDC(None, self.0); }
    }
}

/// A memory context with its own bitmap selected, both freed on drop.
struct Memory {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    bits: *const u32,
}

impl Memory {
    /// A `w` by `h` top-down 32-bit bitmap drawn through a context like `like`.
    unsafe fn new(like: HDC, w: i32, h: i32) -> Result<Memory> {
        let dc = CreateCompatibleDC(Some(like));
        if dc.is_invalid() { return Err(Error::from_thread()); }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = match CreateDIBSection(Some(like), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) if !bits.is_null() => b,
            made => {
                if let Ok(b) = made { let _ = DeleteObject(b.into()); }
                let _ = DeleteDC(dc);
                return Err(Error::from_hresult(E_FAIL));
            }
        };
        let before = SelectObject(dc, bitmap.into());
        Ok(Memory { dc, bitmap, before, bits: bits.cast() })
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: what `new` made; the bitmap is taken out before it goes.
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// A reusable reader for one fixed screen rectangle `(x, y, w, h)` in
/// virtual-screen pixels: keeps the screen DC and DIB section open across
/// repeated grabs so scrolling capture doesn't allocate and tear them down on
/// every frame.
pub struct AreaReader {
    memory: Memory,
    screen: Screen,
    rect: (i32, i32, u32, u32),
}

impl AreaReader {
    pub fn open(rect: (i32, i32, u32, u32)) -> Result<AreaReader> {
        let (_, _, w, h) = rect;
        if w == 0 || h == 0 { return Err(Error::from_hresult(E_FAIL)); }
        let screen = Screen::open()?;
        // SAFETY: `screen.0` is valid for `Memory::new` and stays alive while
        // `AreaReader` exists; `memory` drops before `screen`.
        let memory = unsafe { Memory::new(screen.0, w as i32, h as i32)? };
        Ok(AreaReader { memory, screen, rect })
    }

    pub fn dimensions(&self) -> (u32, u32) { (self.rect.2, self.rect.3) }

    /// Blit the fixed rectangle and convert its pixels into opaque RGBA8 in `out`.
    pub fn grab_into(&self, out: &mut Vec<u8>) -> Result<()> {
        let (x, y, w, h) = self.rect;
        let len = w as usize * h as usize;
        out.resize(len * 4, 0);
        // SAFETY: `self.screen.0` and `self.memory` stay valid for the call,
        // and `self.memory.bits` points to `w * h` `u32` pixels.
        unsafe {
            BitBlt(self.memory.dc, 0, 0, w as i32, h as i32, Some(self.screen.0), x, y, SRCCOPY)?;
            let _ = GdiFlush();
            let pixels = std::slice::from_raw_parts(self.memory.bits, len);
            for (o, &c) in out.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
                *o = (c >> 16 & 0xFF | c & 0xFF00 | (c & 0xFF) << 16 | 0xFF00_0000).to_le_bytes();
            }
        }
        Ok(())
    }
}

/// [`Screen::read`] from any device context.
///
/// # Safety
/// `source` is a device context that stays valid for the call.
unsafe fn read(source: HDC, (x, y, w, h): (i32, i32, u32, u32), mut row: impl FnMut(usize, &[u32])) -> Result<()> {
    if w == 0 || h == 0 { return Ok(()); }
    let memory = Memory::new(source, w as i32, h as i32)?;
    BitBlt(memory.dc, 0, 0, w as i32, h as i32, Some(source), x, y, SRCCOPY)?;
    // The blit may still be on its way; the pixels are ours to read after it.
    let _ = GdiFlush();
    let (w, h) = (w as usize, h as usize);
    let pixels = std::slice::from_raw_parts(memory.bits, w * h);
    for (i, line) in pixels.chunks_exact(w).enumerate() { row(i, line); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part of a bitmap is read where it lies, row by row, top first.
    #[test]
    fn a_part_is_read_row_by_row_from_the_top() {
        unsafe {
            let screen = Screen::open().unwrap();
            let source = Memory::new(screen.0, 8, 6).unwrap();
            let px = std::slice::from_raw_parts_mut(source.bits.cast_mut(), 48);
            for (i, p) in px.iter_mut().enumerate() { *p = (i as u32) << 16 | 0x00_01_02 + i as u32; }
            let want: Vec<Vec<u32>> = (1..4).map(|y| px[y * 8 + 2..y * 8 + 7].to_vec()).collect();
            let mut got = Vec::new();
            read(source.dc, (2, 1, 5, 3), |i, line| {
                assert_eq!(i, got.len());
                got.push(line.iter().map(|p| p & 0xFF_FFFF).collect::<Vec<u32>>());
            }).unwrap();
            let want: Vec<Vec<u32>> = want.into_iter().map(|l| l.into_iter().map(|p| p & 0xFF_FFFF).collect()).collect();
            assert_eq!(got, want);
        }
    }

    #[test]
    fn an_empty_part_reads_nothing() {
        let screen = Screen::open().unwrap();
        screen.read((0, 0, 0, 5), |_, _| panic!("no row")).unwrap();
    }
}
