// Music visualiser: soft vertical light curtains whose height follows the
// spectrum, drifting slowly like an aurora. Written in WGSL.
fn main_image(frag_coord: vec2<f32>) -> vec4<f32> {
    let uv = frag_coord / globals.resolution.xy;
    let t = globals.time * 0.05;
    let y = 1.0 - uv.y;  // 0 at the bottom

    var col = mix(vec3<f32>(0.01, 0.02, 0.04), vec3<f32>(0.02, 0.03, 0.08), uv.y);

    // A gently wandering sample position so the curtains sway.
    let x = fract(uv.x + 0.03 * sin(uv.y * 4.0 + t * 6.0));
    let level = audio_spectrum(x);
    let top = 0.1 + level * 0.75;
    let fade = smoothstep(top, top - 0.35, y) * smoothstep(0.0, 0.08, y);
    let shade = 0.5 + 0.5 * cos(6.2831 * (x * 0.5 + t + vec3<f32>(0.3, 0.5, 0.7)));
    col += shade * fade * (0.25 + 0.75 * level);

    // Brighten a little on the beat.
    col *= 1.0 + 0.3 * audio.level.y;
    return vec4<f32>(col, 1.0);
}
