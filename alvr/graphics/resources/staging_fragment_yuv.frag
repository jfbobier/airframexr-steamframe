#version 450

// Steam Frame (Linux) variant of staging_fragment.frag. The V4L2 decoder's NV12 / P010 picture is
// imported as two plain images, luma (R8 / R16) and interleaved chroma (RG8 / RG16, half size), and
// converted here: the Quest's YCbCr conversion sampler needs an AHardwareBuffer external format.
// BT.709, the matrix the AirFrameXR streamer encodes with; full or limited range from the stream.
layout(set = 0, binding = 0) uniform sampler2D luma_tex;
layout(set = 0, binding = 1) uniform sampler2D chroma_tex;

layout(push_constant) uniform Conversion {
    layout(offset = 16) float sample_scale; // P010 keeps 10 bits in the high bits of 16
    float luma_offset;
    float luma_scale;
    float chroma_center;
    float chroma_scale;
    float chroma_shift_u; // chroma sited with the even luma columns (HEVC default)
} conv;

layout(location = 0) in vec2 uv;
layout(location = 0) out vec4 out_color;

void main() {
    float y = (texture(luma_tex, uv).r * conv.sample_scale - conv.luma_offset) * conv.luma_scale;
    vec2 c = (texture(chroma_tex, uv + vec2(conv.chroma_shift_u, 0.0)).rg * conv.sample_scale
              - conv.chroma_center) * conv.chroma_scale;

    out_color = vec4(y + 1.5748 * c.y,
                     y - 0.187324 * c.x - 0.468124 * c.y,
                     y + 1.8556 * c.x,
                     1.0);
}
