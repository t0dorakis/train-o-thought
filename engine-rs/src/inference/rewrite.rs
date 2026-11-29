//! Native rewrite selection, independent of HTTP and the completion lane.
use std::path::PathBuf;

pub(crate) use super::dream::Dream as RewriteModel;

impl RewriteModel {
    pub(crate) fn installed(registry: &crate::registry::Registry) -> Option<PathBuf> {
        registry.gguf_path(super::dream::ID)
    }
}
