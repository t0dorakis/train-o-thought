//! See [llama-cpp-2](https://crates.io/crates/llama-cpp-2) for a documented and safe API.

#![allow(non_upper_case_globals)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(unpredictable_function_pointer_comparisons)]

include!(concat!(env!("OUT_DIR"), "/bindings.rs"));

// Deprecated names still used by llama-cpp-2 0.1.161. Remove when the wrapper
// migrates upstream. Keep the two legacy size sentinels from llama.cpp.
pub use llama_init_from_model as llama_new_context_with_model;
pub use llama_model_free as llama_free_model;
pub use llama_model_load_from_file as llama_load_model_from_file;
pub use llama_model_n_ctx_train as llama_n_ctx_train;
pub use llama_model_n_embd as llama_n_embd;
pub use llama_state_get_size as llama_get_state_size;
pub use llama_state_load_file as llama_load_session_file;
pub use llama_state_save_file as llama_save_session_file;

/// # Safety
/// `ctx` must be live and `dst` must hold the full serialized context state.
pub unsafe fn llama_copy_state_data(ctx: *mut llama_context, dst: *mut u8) -> usize {
    unsafe { llama_state_get_data(ctx, dst, usize::MAX) }
}

/// # Safety
/// `ctx` must be live and `src` must point to a complete, valid serialized state.
pub unsafe fn llama_set_state_data(ctx: *mut llama_context, src: *const u8) -> usize {
    unsafe { llama_state_set_data(ctx, src, usize::MAX) }
}

// The 0.1.161 timing wrapper constructs this struct directly. Preserve its
// Rust shape, but call the C function with the full upstream ABI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct llama_perf_context_data {
    pub t_start_ms: f64,
    pub t_load_ms: f64,
    pub t_p_eval_ms: f64,
    pub t_eval_ms: f64,
    pub n_p_eval: i32,
    pub n_eval: i32,
    pub n_reused: i32,
}

/// # Safety
/// `ctx` must point to a live context.
pub unsafe fn llama_perf_context(ctx: *const llama_context) -> llama_perf_context_data {
    unsafe extern "C" {
        #[link_name = "llama_perf_context"]
        fn upstream(ctx: *const llama_context) -> llama_perf_context_data_upstream;
    }
    let data = unsafe { upstream(ctx) };
    llama_perf_context_data {
        t_start_ms: data.t_start_ms,
        t_load_ms: data.t_load_ms,
        t_p_eval_ms: data.t_p_eval_ms,
        t_eval_ms: data.t_eval_ms,
        n_p_eval: data.n_p_eval,
        n_eval: data.n_eval,
        n_reused: data.n_reused,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cxx_stdlib_link_directive_is_not_duplicated() {
        let out_dir = env!("OUT_DIR");
        let output_path = std::path::Path::new(out_dir)
            .parent()
            .expect("OUT_DIR should have a parent build directory")
            .join("output");
        let output = std::fs::read_to_string(&output_path).unwrap_or_else(|err| {
            panic!(
                "failed to read build script output {}: {err}",
                output_path.display()
            );
        });
        let cxx_link_count = output
            .lines()
            .filter(|line| *line == "cargo:rustc-link-lib=c++")
            .count();
        assert!(
            cxx_link_count <= 1,
            "build.rs emitted cargo:rustc-link-lib=c++ {cxx_link_count} times; \
             the cc crate auto-link plus the explicit Apple println must not both fire"
        );
        #[cfg(target_os = "macos")]
        assert_eq!(
            cxx_link_count, 1,
            "macOS must still link libc++ exactly once via the explicit Apple directive"
        );
    }
}

/// Compile-time path to the built GGML backend modules directory.
/// Populated by build.rs from `GGML_BACKENDS_DIR`.
/// None on static builds or when the feature is disabled.
pub const BACKENDS_DIR: Option<&str> = option_env!("GGML_BACKENDS_DIR");
