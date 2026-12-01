// Bindgen sees the full upstream layout under a separate name.
#define llama_perf_context_data llama_perf_context_data_upstream
#include "llama.cpp/include/llama.h"
#undef llama_perf_context_data
#include "llama.cpp/ggml/include/gguf.h"

#ifdef LLAMA_RS_BUILD_COMMON
#include "wrapper_common.h"
#endif
