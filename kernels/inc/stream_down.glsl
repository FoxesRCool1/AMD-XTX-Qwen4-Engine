// The job list is grouped by expert. The caller admits only its first job.
layout(buffer_reference, scalar, buffer_reference_align = 16) writeonly buffer StreamOut { uvec4 v[]; };
void fetch_down(uint64_t src, uint64_t dst, uint tile, uint e, uint work) {
    // 256 rows, 72 KiB per expert, nine groups of 8 KiB.
    W128 host = W128(src + uint64_t(e * 8u + tile) * 73728ul);
    StreamOut next = StreamOut(dst + uint64_t(e) * 73728ul);
    uint at = work * 512u + gl_LocalInvocationIndex;
    uvec4 a = host.v[at], b = host.v[at + 256u];
    next.v[at] = a;
    next.v[at + 256u] = b;
}
