// Music visualiser: a ring whose edge is the spectrum, mirrored left and
// right, pulsing with the bass over a soft vignette.
void mainImage(out vec4 fragColor, in vec2 fragCoord)
{
    vec2 p = (fragCoord - 0.5 * iResolution.xy) / iResolution.y;
    float r = length(p);
    float a = atan(p.y, p.x);              // -pi..pi
    float x = abs(a) / 3.14159;            // 0 at the right, 1 at the left
    float bass = iAudioLevel.y;

    float radius = 0.22 + 0.04 * bass;
    float spike = audioSpectrum(x * 0.85) * 0.18;
    float edge = radius + spike;

    vec3 hue = 0.55 + 0.45 * cos(6.2831 * (x * 0.6 + iTime * 0.03 + vec3(0.0, 0.33, 0.67)));
    vec3 col = vec3(0.015, 0.01, 0.03) + hue * 0.08 * bass * smoothstep(0.9, 0.0, r);

    // The spiky outline, and a fainter fill inside it.
    float d = abs(r - edge);
    col += hue * smoothstep(0.006, 0.0, d);
    col += hue * 0.12 * smoothstep(edge, radius * 0.6, r) * step(r, edge);
    // Glow that grows with the overall level.
    col += hue * 0.02 * audioLevel() / max(d, 0.01);

    fragColor = vec4(col, 1.0);
}
