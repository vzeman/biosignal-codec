//! Encoder-only alternatives for BPX1 spatial residuals.
use super::{bad, io};
use std::ffi::c_void;
use std::ptr::NonNull;

extern "C" {
    fn ZSTD_createCCtx() -> *mut c_void;
    fn ZSTD_freeCCtx(ctx: *mut c_void) -> usize;
    fn ZSTD_CCtx_setParameter(ctx: *mut c_void, key: i32, value: i32) -> usize;
    fn ZSTD_compress2(
        ctx: *mut c_void,
        dst: *mut u8,
        cap: usize,
        src: *const u8,
        len: usize,
    ) -> usize;
}

/// One private compression context per encoding stream.
pub(crate) struct Compressor {
    ptr: NonNull<c_void>,
    buf: Vec<u8>,
}
impl Drop for Compressor {
    fn drop(&mut self) {
        // SAFETY: the unique context returned by createCCtx is freed exactly once.
        unsafe {
            ZSTD_freeCCtx(self.ptr.as_ptr());
        }
    }
}
impl Compressor {
    pub fn new() -> io::Result<Self> {
        // SAFETY: no inputs. Check allocation before use.
        let ptr = NonNull::new(unsafe { ZSTD_createCCtx() }).ok_or_else(bad)?;
        let ctx = Self {
            ptr,
            buf: Vec::new(),
        };
        // Public zstd.h parameters: compressionLevel, hashLog, minMatch, strategy (dfast).
        for (key, value) in [(100, 1), (102, 15), (105, 7), (107, 2)] {
            // SAFETY: only this constructor can access the live context.
            if unsafe { super::ZSTD_isError(ZSTD_CCtx_setParameter(ptr.as_ptr(), key, value)) } != 0
            {
                return Err(bad());
            }
        }
        Ok(ctx)
    }
    pub fn window(&mut self, window: i32, hash: i32) -> io::Result<()> {
        for (key, value) in [(101, window), (102, hash)] {
            // SAFETY: self uniquely owns a live, idle compression context.
            if unsafe { super::ZSTD_isError(ZSTD_CCtx_setParameter(self.ptr.as_ptr(), key, value)) }
                != 0
            {
                return Err(bad());
            }
        }
        Ok(())
    }
    pub fn compress(&mut self, src: &[u8]) -> io::Result<&[u8]> {
        let cap = src.len() + 65536;
        if self.buf.len() < cap {
            self.buf.resize(cap, 0);
        }
        // SAFETY: live exclusive context, disjoint slices, lengths bounded by the allocations.
        let n = unsafe {
            ZSTD_compress2(
                self.ptr.as_ptr(),
                self.buf.as_mut_ptr(),
                cap,
                src.as_ptr(),
                src.len(),
            )
        };
        if n > cap || unsafe { super::ZSTD_isError(n) } != 0 {
            return Err(bad());
        }
        Ok(&self.buf[..n])
    }
}

/// Grow a prediction order from the most connected channel. Prefer channels
/// which already have a strongly correlated reference in the decoded set.
pub fn order(gram: &[Vec<f64>]) -> Vec<usize> {
    let ch = gram.len();
    let strength = |i: usize, j: usize| gram[i][j].powi(2) / (gram[i][i] * gram[j][j]);
    let mut scores: Vec<f64> = (0..ch)
        .map(|i| (0..ch).map(|j| strength(i, j)).sum())
        .collect();
    let mut result = Vec::with_capacity(ch);
    for step in 0..ch {
        let j = (0..ch)
            .max_by(|&a, &b| scores[a].total_cmp(&scores[b]))
            .unwrap();
        result.push(j);
        if step == 0 {
            scores.fill(0.);
        }
        scores[j] = -1.;
        for (i, s) in scores.iter_mut().enumerate() {
            if *s >= 0. {
                *s = s.max(strength(i, j));
            }
        }
    }
    result
}
