uniform sampler2D shadowMap{i};
uniform mat4 toMap{i};
uniform float texelStep{i};
uniform vec3 sunColor{i};
uniform vec3 sunDir{i};

float lit{i}(vec3 at, vec3 n)
{
    float facing = dot(n, -sunDir{i});
    if (facing <= 0.0) return 0.0;
    // Keep a surface from shadowing itself: the flatter the light, the more the point is lifted off the surface
    vec3 p = (toMap{i} * vec4(at + n * texelStep{i} * (1.5 + 3.0 * (1.0 - facing)), 1.0)).xyz;
    vec2 size = vec2(textureSize(shadowMap{i}, 0));
    if (any(lessThan(p.xy, vec2(0.0))) || any(greaterThan(p.xy, vec2(1.0)))) return 1.0;
    // Average of 3x3 texels with interpolated edges: no steps, slightly soft
    vec2 q = p.xy * size - 0.5;
    ivec2 k = ivec2(floor(q));
    vec2 f = q - vec2(k);
    float z = min(p.z, 0.99999), total = 0.0;
    for (int y = -1; y <= 2; y++) {
        for (int x = -1; x <= 2; x++) {
            float a = x == -1 ? 1.0 - f.x : (x == 2 ? f.x : 1.0);
            float b = y == -1 ? 1.0 - f.y : (y == 2 ? f.y : 1.0);
            ivec2 t = clamp(k + ivec2(x, y), ivec2(0), ivec2(size) - 1);
            total += a * b * step(z, texelFetch(shadowMap{i}, t, 0).x);
        }
    }
    return total / 9.0;
}

vec3 calculate_lighting{i}(vec3 surface_color, vec3 position, vec3 normal, vec3 view_direction, float metallic, float roughness, float occlusion)
{
    return calculate_light(sunColor{i}, -sunDir{i}, surface_color, view_direction, normal, metallic, roughness) * lit{i}(position, normal);
}
