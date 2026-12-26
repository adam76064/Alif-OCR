//! Loads Chrome's ScreenAI library and reads the pictures it is given. `alif_screen_ai::ScreenAi` runs it.
//!
//! It gets the folder of the library, then on standard input for each picture its width, its height (both `u32`,
//! smallest byte first) and one byte a pixel. Each answer is [`ANSWER`], its length, and the message as it came. The
//! first answer is the longest side a picture may have.
//!
//! How to call the library, and the shape of the picture it wants, come from Locro, whose author found them out:
//! https://github.com/sergiocorreia/clv-locro (MIT License, Copyright (c) 2026 Sergio Correia).

use alif_screen_ai::{ANSWER, LIBRARY, NOTHING};
use anyhow::{Context, Result};
use libloading::Library;
use std::ffi::{c_char, c_void, CStr};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::OnceLock;

/// Functions of Chrome itself that the library names on Linux but does not call while reading.
#[cfg(target_os = "linux")]
mod chrome {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    #[no_mangle]
    extern "C" fn unsupported_gzopen(_: *const c_void, _: *const c_void) -> *mut c_void {
        null_mut()
    }
    #[no_mangle]
    extern "C" fn unsupported_gzread(_: *mut c_void, _: *mut c_void, _: u32) -> i32 {
        0
    }
    #[no_mangle]
    extern "C" fn unsupported_gzclose(_: *mut c_void) -> i32 {
        0
    }
    #[no_mangle]
    extern "C" fn _ZN12threadlogger21EnableThreadedLoggingEi(_: i32) {}

    /// Keeps them in the program, where nothing else uses them.
    #[used]
    static KEEP: (
        extern "C" fn(*const c_void, *const c_void) -> *mut c_void,
        extern "C" fn(*mut c_void, *mut c_void, u32) -> i32,
        extern "C" fn(*mut c_void) -> i32,
        extern "C" fn(i32),
    ) = (unsupported_gzopen, unsupported_gzread, unsupported_gzclose, _ZN12threadlogger21EnableThreadedLoggingEi);
}

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// The library asks for its models by name.
fn model(name: *const c_char) -> Option<PathBuf> {
    // SAFETY: the library gives a C string.
    let name = (!name.is_null()).then(|| unsafe { CStr::from_ptr(name) })?;
    Some(FOLDER.get()?.join(name.to_str().ok()?))
}

extern "C" fn model_size(name: *const c_char) -> u32 {
    model(name).and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len() as u32)
}

extern "C" fn model_content(name: *const c_char, size: u32, to: *mut c_void) {
    let Some(content) = model(name).and_then(|p| std::fs::read(p).ok()) else { return };
    let size = content.len().min(size as usize);
    // SAFETY: `to` has room for as many bytes as the library said.
    unsafe { std::ptr::copy_nonoverlapping(content.as_ptr(), to.cast(), size) }
}

/// Skia's `SkBitmap`, as the library has it in memory.
#[repr(C)]
struct Bitmap {
    owner: *const Owner,
    pixels: *const u8,
    row_bytes: usize,
    colour_space: *const c_void,
    colour_type: i32,
    alpha_type: i32,
    width: i32,
    height: i32,
    flags: u8,
}

/// Skia's `SkPixelRef`. The library only looks whether there is one.
#[repr(C)]
struct Owner {
    functions: *const [*const c_void; 16],
    uses: i32,
    width: i32,
    height: i32,
    pixels: *const u8,
    row_bytes: usize,
    rest: [u8; 64],
}

type Size = extern "C" fn(*const c_char) -> u32;
type Content = extern "C" fn(*const c_char, u32, *mut c_void);

struct Reader {
    library: Library,
}

impl Reader {
    fn load(folder: &Path) -> Result<Self> {
        let path = folder.join(LIBRARY);
        // SAFETY: loading Chrome's library runs its start-up code, which is what the person asked for.
        #[cfg(windows)]
        let library = unsafe {
            use libloading::os::windows::{
                Library, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
            };
            let flags = LOAD_LIBRARY_SEARCH_DEFAULT_DIRS | LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR;
            Library::load_with_flags(&path, flags).map(Into::into)
        };
        #[cfg(not(windows))]
        let library = unsafe { Library::new(&path) };
        Ok(Self { library: library.with_context(|| format!("cannot load {}", path.display()))? })
    }

    /// Loads the models. Returns the longest side a picture may have.
    fn start(&self) -> Result<Option<u32>> {
        // SAFETY: the types are those Chromium calls these functions with.
        unsafe {
            self.library.get::<extern "C" fn(Size, Content)>(b"SetFileContentFunctions")?(model_size, model_content);
            if !self.library.get::<extern "C" fn() -> bool>(b"InitOCRUsingCallback")?() {
                return Ok(None);
            }
            Ok(Some(self.library.get::<extern "C" fn() -> u32>(b"GetMaxImageDimension")?()))
        }
    }

    fn read(&self, grey: &[u8], width: u32, height: u32) -> Result<Option<Vec<u8>>> {
        let pixels: Vec<u8> = grey.iter().flat_map(|&g| [g, g, g, 255]).collect();
        let (width, height, row_bytes) = (width as i32, height as i32, width as usize * 4);
        let functions = [null(); 16];
        let pixels = pixels.as_ptr();
        let owner = Owner { functions: &functions, uses: 1, width, height, pixels, row_bytes, rest: [0; 64] };
        let bitmap = Bitmap {
            owner: &owner,
            pixels,
            row_bytes,
            colour_space: null(),
            colour_type: 6, // blue, green, red, opacity
            alpha_type: 2,  // colours multiplied by the opacity
            width,
            height,
            flags: 0,
        };
        let mut length = 0;
        // SAFETY: the types are those Chromium calls these functions with, and everything lives until the end.
        unsafe {
            let read = self.library.get::<extern "C" fn(*const Bitmap, *mut u32) -> *mut u8>(b"PerformOCR")?;
            let free = self.library.get::<extern "C" fn(*mut u8)>(b"FreeLibraryAllocatedCharArray")?;
            let answer = read(&bitmap, &mut length);
            if answer.is_null() {
                return Ok(None);
            }
            let copy = std::slice::from_raw_parts(answer, length as usize).to_vec();
            free(answer);
            Ok(Some(copy))
        }
    }
}

fn answer(what: Option<&[u8]>) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    out.write_all(&ANSWER)?;
    out.write_all(&what.map_or(NOTHING, |w| w.len() as u32).to_le_bytes())?;
    out.write_all(what.unwrap_or_default())?;
    out.flush()
}

fn main() -> Result<()> {
    let folder = PathBuf::from(std::env::args_os().nth(1).context("say in which folder ScreenAI is")?);
    let reader = Reader::load(FOLDER.get_or_init(|| folder))?;
    let max_side = reader.start()?;
    answer(max_side.map(u32::to_le_bytes).as_ref().map(|m| &m[..]))?;
    let mut from = std::io::stdin().lock();
    while max_side.is_some() {
        let mut size = [0; 8];
        match from.read_exact(&mut size) {
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => break,
            other => other?,
        }
        let side = |k: usize| u32::from_le_bytes([size[k], size[k + 1], size[k + 2], size[k + 3]]);
        let (width, height) = (side(0), side(4));
        let mut grey = vec![0; width as usize * height as usize];
        from.read_exact(&mut grey)?;
        answer(reader.read(&grey, width, height)?.as_deref())?;
    }
    // Leaves at once: the library's own threads are not made to be tidied up.
    std::process::exit(0)
}
