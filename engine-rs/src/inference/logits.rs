//! Highest logit, breaking ties in vocabulary order.
#[cfg(target_os = "macos")]
#[link(name = "Accelerate", kind = "framework")]
unsafe extern "C" {
    fn vDSP_maxvi(input: *const f32, stride: isize, value: *mut f32, index: *mut usize, len: usize);
}
#[cfg(target_os = "macos")]
pub(super) fn argmax(xs: &[f32]) -> Option<usize> {
    if xs.is_empty() {
        return None;
    }
    let (mut v, mut i) = (0., 0);
    // SAFETY: xs has len readable floats, both outputs are valid.
    unsafe {
        vDSP_maxvi(xs.as_ptr(), 1, &mut v, &mut i, xs.len());
    }
    Some(i)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn argmax(xs: &[f32]) -> Option<usize> {
    xs.iter()
        .enumerate()
        .max_by(|(a, x), (b, y)| x.total_cmp(y).then(b.cmp(a)))
        .map(|(i, _)| i)
}
