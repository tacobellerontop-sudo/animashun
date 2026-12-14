// Soft drifting plasma. Cheap: a handful of sin/cos per pixel.
void mainImage(out vec4 fragColor, in vec2 fragCoord)
{
    vec2 uv = fragCoord / iResolution.xy;
    vec2 p = (fragCoord - 0.5 * iResolution.xy) / iResolution.y;
    float t = iTime * 0.15;

    float v = sin(p.x * 3.0 + t);
    v += sin((p.y * 3.0 + t) * 0.7);
    v += sin(length(p * 2.5 + vec2(sin(t * 0.8), cos(t * 0.6))) * 3.0 - t * 2.0);
    v *= 0.5;

    vec3 a = vec3(0.10, 0.12, 0.25);
    vec3 b = vec3(0.35, 0.25, 0.45);
    vec3 col = a + b * (0.5 + 0.5 * cos(6.2831 * (v * 0.35 + vec3(0.0, 0.15, 0.30))));
    col *= 0.85 + 0.15 * uv.y; // slightly brighter at the top

    fragColor = vec4(col, 1.0);
}
