// llama.cpp loads its parts by asking each for ggml_backend_init. The builds of its part for Qualcomm's NPU do not have that
// function, so this small library has it and passes the question on. It takes the place of the part, whose file gets another name.
#ifdef _WIN32
__declspec(dllimport) void *ggml_backend_hexagon_reg(void);
__declspec(dllexport)
#else
void *ggml_backend_hexagon_reg(void);
#endif
void *ggml_backend_init(void) { return ggml_backend_hexagon_reg(); }
