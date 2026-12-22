// 与 AboutFlowBackdrop.tsx 保持相同的流场、调色和坐标方向。
cbuffer Flow : register(b0) {
    float2 uResolution;
    float uTime;
    float3 uBaseColor;
    float3 uPaleColor;
    float3 uVividColor;
    float3 uCobaltColor;
    float3 uDeepColor;
    float3 uHighlightColor;
};
RWTexture2D<unorm float4> outputImage : register(u0);

float hash(float2 pos) {
  pos = frac(pos * float2(123.34, 456.21));
  pos += dot(pos, pos + 45.32);
  return frac(pos.x * pos.y);
}

float valueNoise(float2 pos) {
  float2 cell = floor(pos);
  float2 local = frac(pos);
  local = local * local * (3.0 - 2.0 * local);

  return lerp(
    lerp(hash(cell), hash(cell + float2(1.0, 0.0)), local.x),
    lerp(hash(cell + float2(0.0, 1.0)), hash(cell + float2(1.0, 1.0)), local.x),
    local.y
  );
}

float fbm(float2 pos) {
  float value = 0.0;
  float amplitude = 0.56;

  for (int index = 0; index < 5; index++) {
    value += amplitude * valueNoise(pos);
    pos = float2(0.8 * pos.x - 0.6 * pos.y, 0.6 * pos.x + 0.8 * pos.y) * 2.0 + 3.7;
    amplitude *= 0.5;
  }

  return value;
}

float2 vortex(float2 pos, float2 centre, float radius, float spin) {
  float2 offset = pos - centre;
  float angle = exp(-dot(offset, offset) / (radius * radius)) * spin;
  float sine = sin(angle);
  float cosine = cos(angle);
  return centre + float2(cosine * offset.x + sine * offset.y, cosine * offset.y - sine * offset.x);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
  if (any(id.xy >= uResolution)) return;
  float2 frag = float2(id.x + 0.5, uResolution.y - id.y - 0.5);
  float2 uv = frag / uResolution;
  float aspect = uResolution.x / uResolution.y;
  float time = uTime * 0.48;
  float2 pos = uv * float2(aspect, 1.0) * 1.62;

  // 不同尺度的旋涡叠在缓慢的底流上，让纹理卷曲、分叉，而非周期性排列。
  pos = vortex(pos, float2(aspect * 0.67, 0.58) * 1.62,
    1.38, 1.05 + 0.38 * sin(time * 0.31));
  pos = vortex(pos, float2(aspect * 0.88, 0.22) * 1.62,
    0.72, -1.4 + 0.32 * cos(time * 0.24));

  float2 flow = float2(
    fbm(pos + time * float2(0.24, 0.08)),
    fbm(pos + time * float2(-0.16, 0.2) + 5.2)
  );
  float2 eddy = float2(
    fbm(pos + 2.45 * flow + time * float2(0.13, -0.18) + 1.7),
    fbm(pos + 2.45 * flow + time * float2(-0.1, 0.15) + 8.3)
  );
  float cloud = fbm(pos + 3.1 * eddy);
  float ink = cloud + 0.42 * eddy.x + 0.18 * flow.y;
  float darkSurface = 1.0 - smoothstep(0.16, 0.4,
    dot(uBaseColor, float3(0.2126, 0.7152, 0.0722)));
  float3 radiance = min(1.0, uHighlightColor * (1.0 + darkSurface * 0.28));

  float3 fluid = lerp(uPaleColor, uCobaltColor, smoothstep(0.2, 0.68, cloud));
  fluid = lerp(fluid, uVividColor, smoothstep(0.45, 0.88, flow.x) * 0.72);
  fluid = lerp(fluid, uDeepColor, smoothstep(0.46, 0.89, eddy.y) * 0.84);

  // 大片乳白雾气、柔亮的卷边与细密光脉分开着色，保留流体内部的深度。
  float pearl = 1.0 - smoothstep(0.035, 0.17, abs(ink - 0.76));
  fluid = lerp(fluid, radiance, pearl * 0.78);
  float veinDistance = abs(sin(ink * 11.5 + flow.x * 0.9));
  float veinMask = smoothstep(0.27, 0.72, eddy.x) * smoothstep(0.26, 0.64, cloud);
  float filament = (1.0 - smoothstep(0.04, 0.24, veinDistance)) * veinMask;
  float aura = (1.0 - smoothstep(0.1, 0.58, veinDistance)) * veinMask;
  fluid = lerp(fluid, uPaleColor, aura * 0.2);
  fluid = lerp(fluid, radiance, filament * 0.44);

  float reveal = uv.x + 0.2 * (flow.y - 0.5) + 0.14 * (eddy.x - 0.5);
  float compact = 1.0 - smoothstep(1.7, 3.0, aspect);
  float colourZone = smoothstep(lerp(0.16, 0.5, compact), lerp(0.9, 1.03, compact), reveal);
  float density = smoothstep(0.2, 0.82, cloud + 0.3 * eddy.x);
  float pigment = clamp(colourZone * (0.3 + 0.94 * density), 0.0, 1.0);
  float rightDepth = smoothstep(0.6, 1.0, uv.x + 0.12 * eddy.y);
  fluid = lerp(fluid, uDeepColor, rightDepth * 0.3 * (1.0 - pearl * 0.5));

  float3 colour = lerp(uBaseColor, fluid, pigment);
  // 微弱的静态颗粒只用于消除平滑色阶，不随时间闪烁。
  colour += (hash(frag) - 0.5) * 0.003 * pigment;
  outputImage[id.xy] = float4(colour.bgr, 1.0);
}
