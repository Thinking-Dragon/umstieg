import type * as maplibregl from 'maplibre-gl';

const VERT_SRC = `
attribute vec2 a_pos;
varying vec2 v_uv;
void main() {
  v_uv = a_pos * 0.5 + 0.5;
  gl_Position = vec4(a_pos, 0.0, 1.0);
}
`;

const FRAG_SRC = `
precision highp float;
uniform sampler2D u_tex;
uniform vec2 u_texel;
uniform float u_dark;
uniform float u_pitchFactor;
varying vec2 v_uv;

float luma(vec3 c) {
  return dot(c, vec3(0.299, 0.587, 0.114));
}

vec3 adjustSat(vec3 c, float sat) {
  float g = luma(c);
  return mix(vec3(g), c, sat);
}

float hash21(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}

float valueNoise(vec2 p) {
  vec2 i = floor(p);
  vec2 f = fract(p);
  vec2 u = f * f * (3.0 - 2.0 * f);
  float a = hash21(i);
  float b = hash21(i + vec2(1.0, 0.0));
  float c = hash21(i + vec2(0.0, 1.0));
  float d = hash21(i + vec2(1.0, 1.0));
  return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

float organicFbm(vec2 p) {
  float v = 0.0;
  float amp = 0.55;
  mat2 rot = mat2(0.8, 0.6, -0.6, 0.8);
  for (int i = 0; i < 3; i++) {
    v += amp * valueNoise(p);
    p = rot * p * 2.07 + vec2(17.3, 9.1);
    amp *= 0.48;
  }
  return v;
}

vec3 bilateralSmooth(vec2 uv, vec3 center, vec2 stepSize, float sigmaColor) {
  vec3 acc = center;
  float wSum = 1.0;
  vec2 offsets[8];
  offsets[0] = vec2(-1.0,  0.0);
  offsets[1] = vec2( 1.0,  0.0);
  offsets[2] = vec2( 0.0, -1.0);
  offsets[3] = vec2( 0.0,  1.0);
  offsets[4] = vec2(-1.0, -1.0);
  offsets[5] = vec2( 1.0, -1.0);
  offsets[6] = vec2(-1.0,  1.0);
  offsets[7] = vec2( 1.0,  1.0);
  for (int i = 0; i < 8; i++) {
    vec3 s = texture2D(u_tex, uv + offsets[i] * stepSize).rgb;
    float dc = length(s - center);
    float w = exp(-(dc * dc) / (2.0 * sigmaColor * sigmaColor));
    acc += s * w;
    wSum += w;
  }
  return acc / wSum;
}

vec3 softBlur(vec2 uv, vec2 radius) {
  vec3 sum = texture2D(u_tex, uv).rgb * 0.24;
  sum += texture2D(u_tex, uv + vec2( radius.x,  0.0)).rgb * 0.11;
  sum += texture2D(u_tex, uv + vec2(-radius.x,  0.0)).rgb * 0.11;
  sum += texture2D(u_tex, uv + vec2( 0.0,  radius.y)).rgb * 0.11;
  sum += texture2D(u_tex, uv + vec2( 0.0, -radius.y)).rgb * 0.11;
  sum += texture2D(u_tex, uv + vec2( radius.x,  radius.y)).rgb * 0.08;
  sum += texture2D(u_tex, uv + vec2(-radius.x,  radius.y)).rgb * 0.08;
  sum += texture2D(u_tex, uv + vec2( radius.x, -radius.y)).rgb * 0.08;
  sum += texture2D(u_tex, uv + vec2(-radius.x, -radius.y)).rgb * 0.08;
  return sum;
}

void main() {
  vec4 sample0 = texture2D(u_tex, v_uv);
  vec3 c = sample0.rgb;

  vec3 smoothC = bilateralSmooth(v_uv, c, u_texel * 1.4, 0.11);
  vec3 glow = softBlur(v_uv, u_texel * 4.5);
  float hi = smoothstep(u_dark > 0.5 ? 0.34 : 0.76, 0.98, luma(glow));
  vec3 warmSun = u_dark > 0.5 ? vec3(0.76, 0.85, 1.0) : vec3(1.0, 0.97, 0.91);
  vec3 outRgb = smoothC + glow * warmSun * hi * (u_dark > 0.5 ? 0.24 : 0.18);
  outRgb = adjustSat(outRgb, u_dark > 0.5 ? 1.04 : 0.94);

  if (u_dark > 0.5) {
    outRgb = mix(vec3(0.08, 0.11, 0.16), vec3(1.0), pow(clamp(outRgb, 0.0, 1.0), vec3(0.92)));
  } else {
    outRgb = smoothstep(vec3(-0.02), vec3(1.02), outRgb);
  }

  float blueDom = c.b - max(c.r * 1.05, c.g * 0.92);
  float waterMask = smoothstep(0.05, 0.14, blueDom) * smoothstep(0.06, 0.18, c.b - c.r);
  if (waterMask > 0.01) {
    float fresnel = pow(smoothstep(0.15, 0.98, v_uv.y), 1.6) * (0.28 + 0.72 * u_pitchFactor);
    vec3 skyRefl = u_dark > 0.5 ? vec3(0.24, 0.38, 0.58) : vec3(0.86, 0.94, 1.0);
    float ripple = organicFbm(vec2(gl_FragCoord.x * 0.022, gl_FragCoord.y * 0.055));
    float shimmer = smoothstep(0.56, 0.82, ripple) * (u_dark > 0.5 ? 0.09 : 0.12);
    outRgb = mix(outRgb, skyRefl, waterMask * fresnel * (u_dark > 0.5 ? 0.32 : 0.42));
    outRgb += warmSun * shimmer * waterMask;
  }

  float wash = (organicFbm(gl_FragCoord.xy * 0.011) - 0.52) * 0.032;
  float tooth = (hash21(gl_FragCoord.xy) - 0.5) * 0.012;
  outRgb += vec3(wash + tooth) * (1.0 - waterMask * 0.65);

  float horizon = smoothstep(0.62, 1.0, v_uv.y) * u_pitchFactor;
  vec3 haze = u_dark > 0.5 ? vec3(0.14, 0.20, 0.30) : vec3(0.92, 0.95, 0.98);
  outRgb = mix(outRgb, haze, horizon * 0.36);

  gl_FragColor = vec4(clamp(outRgb, 0.0, 1.0), sample0.a);
}
`;

function compileShader(
  gl: WebGLRenderingContext,
  type: number,
  src: string,
): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, src);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    console.error('Shader compile error:', gl.getShaderInfoLog(shader));
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

export function createSilkBloomShaderLayer(
  isDarkFn: () => boolean,
): maplibregl.CustomLayerInterface {
  let mapRef: maplibregl.Map | null = null;
  let program: WebGLProgram | null = null;
  let vbo: WebGLBuffer | null = null;
  let tex: WebGLTexture | null = null;
  let texW = 0;
  let texH = 0;
  let aPosLoc = -1;
  let uTexLoc: WebGLUniformLocation | null = null;
  let uTexelLoc: WebGLUniformLocation | null = null;
  let uDarkLoc: WebGLUniformLocation | null = null;
  let uPitchFactorLoc: WebGLUniformLocation | null = null;

  return {
    id: 'umstieg-silk-bloom-shader',
    type: 'custom',
    renderingMode: '2d',

    onAdd(map: maplibregl.Map, gl: WebGLRenderingContext) {
      mapRef = map;
      const vs = compileShader(gl, gl.VERTEX_SHADER, VERT_SRC);
      const fs = compileShader(gl, gl.FRAGMENT_SHADER, FRAG_SRC);
      if (!vs || !fs) return;
      program = gl.createProgram();
      if (!program) return;
      gl.attachShader(program, vs);
      gl.attachShader(program, fs);
      gl.linkProgram(program);
      gl.deleteShader(vs);
      gl.deleteShader(fs);
      if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
        console.error('Shader link error:', gl.getProgramInfoLog(program));
        gl.deleteProgram(program);
        program = null;
        return;
      }

      aPosLoc = gl.getAttribLocation(program, 'a_pos');
      uTexLoc = gl.getUniformLocation(program, 'u_tex');
      uTexelLoc = gl.getUniformLocation(program, 'u_texel');
      uDarkLoc = gl.getUniformLocation(program, 'u_dark');
      uPitchFactorLoc = gl.getUniformLocation(program, 'u_pitchFactor');

      vbo = gl.createBuffer();
      gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
      gl.bufferData(
        gl.ARRAY_BUFFER,
        new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]),
        gl.STATIC_DRAW,
      );

      tex = gl.createTexture();
      gl.bindTexture(gl.TEXTURE_2D, tex);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    },

    render(gl: WebGLRenderingContext) {
      if (!program || !vbo || !tex || aPosLoc < 0) {
        return;
      }
      const vp = gl.getParameter(gl.VIEWPORT) as Int32Array;
      const w = vp[2];
      const h = vp[3];
      if (w <= 0 || h <= 0) {
        return;
      }

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, tex);
      if (w !== texW || h !== texH) {
        texW = w;
        texH = h;
        gl.copyTexImage2D(gl.TEXTURE_2D, 0, gl.RGBA, vp[0], vp[1], w, h, 0);
      } else {
        gl.copyTexSubImage2D(gl.TEXTURE_2D, 0, 0, 0, vp[0], vp[1], w, h);
      }

      const pitch = mapRef ? mapRef.getPitch() : 0;
      const pitchFactor = Math.max(0, Math.min(1, (pitch - 12) / 36));

      gl.disable(gl.DEPTH_TEST);
      gl.disable(gl.STENCIL_TEST);
      gl.disable(gl.CULL_FACE);
      gl.disable(gl.BLEND);

      gl.useProgram(program);
      gl.uniform1i(uTexLoc, 0);
      gl.uniform2f(uTexelLoc, 1.0 / w, 1.0 / h);
      gl.uniform1f(uDarkLoc, isDarkFn() ? 1.0 : 0.0);
      gl.uniform1f(uPitchFactorLoc, pitchFactor);

      gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
      gl.enableVertexAttribArray(aPosLoc);
      gl.vertexAttribPointer(aPosLoc, 2, gl.FLOAT, false, 0, 0);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
      gl.disableVertexAttribArray(aPosLoc);
      gl.bindBuffer(gl.ARRAY_BUFFER, null);
      gl.bindTexture(gl.TEXTURE_2D, null);
    },

    onRemove(_map: maplibregl.Map, gl: WebGLRenderingContext) {
      if (tex) gl.deleteTexture(tex);
      if (vbo) gl.deleteBuffer(vbo);
      if (program) gl.deleteProgram(program);
      mapRef = null;
      tex = null;
      vbo = null;
      program = null;
      texW = 0;
      texH = 0;
    },
  };
}
