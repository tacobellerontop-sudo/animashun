// Music visualiser: spectrum bars with a reflection, the waveform as a
// thin line, and a background that breathes with the bass. Reads what
// your speakers play; silent music just shows a calm gradient.
void mainImage(out vec4 fragColor, in vec2 fragCoord)
{
    vec2 uv = fragCoord / iResolution.xy;
    float bass = iAudioLevel.y;

    // Background: dark gradient that brightens slightly on the beat.
    vec3 col = mix(vec3(0.02, 0.02, 0.06), vec3(0.08, 0.04, 0.14), uv.y);
    col += vec3(0.10, 0.04, 0.16) * bass * (1.0 - uv.y);

    // 64 bars across the bottom third, with a small gap between them.
    float x = uv.x;
    float band = floor(x * 64.0) / 64.0;
    float cell = fract(x * 64.0);
    float h = audioSpectrum(band + 0.5 / 64.0) * 0.45;
    float base = 0.18;
    float hue = band;
    vec3 barCol = 0.55 + 0.45 * cos(6.2831 * (hue * 0.8 + vec3(0.0, 0.33, 0.67)));
    if (cell > 0.12 && cell < 0.88) {
        float y = (1.0 - uv.y) - base;
        if (y > 0.0 && y < h) {
            col = mix(col, barCol, 0.9);
        } else if (y < 0.0 && -y < h * 0.5) {
            // Reflection under the baseline, fading out.
            col += barCol * 0.25 * (1.0 + y / (h * 0.5));
        }
    }

    // Waveform across the upper middle.
    float w = audioWave(uv.x) * 0.08;
    float d = abs((1.0 - uv.y) - (0.62 + w));
    col += vec3(0.6, 0.8, 1.0) * smoothstep(0.004, 0.0, d) * (0.4 + audioLevel());

    fragColor = vec4(col, 1.0);
}
