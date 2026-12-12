// fit_rect.glsl — a rounded rectangle with a translucent fill and an outline
// ring along its edge, for the fit-rect selection box and the frames it picks.
// Distances are in shader-logical units (`v_coords * size`); u_aa_scale converts
// them to output pixels, keeping the anti-aliasing band one pixel wide.
precision highp float;
varying vec2 v_coords;
uniform float alpha;
uniform vec2 size;
uniform float u_radius;     // corner radius, shader-logical
uniform float u_line;       // outline width, shader-logical
uniform float u_aa_scale;   // output pixels per shader-logical unit
uniform vec4 u_fill;        // premultiplied
uniform vec4 u_line_color;  // premultiplied

float rounded_box(vec2 p, vec2 half_size, float r) {
    vec2 q = abs(p) - half_size + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

void main() {
    vec2 half_size = size * 0.5;
    float d = rounded_box(v_coords * size - half_size, half_size, u_radius);
    float aa = 0.5 / u_aa_scale;
    float inside = 1.0 - smoothstep(-aa, aa, d);
    float ring = inside * smoothstep(-aa, aa, d + u_line);
    gl_FragColor = (u_fill * (inside - ring) + u_line_color * ring) * alpha;
}
