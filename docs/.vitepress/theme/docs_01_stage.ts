const FOCAL = 2.6
const GRID = 384
const EXTENT = 1.35
const UNIT = 212
const SOFTNESS = 1.6
const FLAKES = 34
const WIDE = 5.62
const TALL = 5.95

const MARK =
  'M-7.6-63.9A9 9 0 0 0 7.6-63.9L97-204.1A17 17 0 0 1 111.3-212L204.6-212A17 17 0 0 1 220.8-189.8L187.6-87.2A8 8 0 0 1 174.9-83.5L160-95.8A8 8 0 0 0 147.1-91.4L121 21.2A8 8 0 0 1 108 25.5L91.2 11.2A8 8 0 0 0 78 17.3L78 195A17 17 0 0 1 61 212L-61 212A17 17 0 0 1-78 195L-78 17.3A8 8 0 0 0-91.2 11.2L-108 25.5A8 8 0 0 1-121 21.2L-147.1-91.4A8 8 0 0 0-160-95.8L-174.9-83.5A8 8 0 0 1-187.6-87.2L-220.8-189.8A17 17 0 0 1-204.6-212L-111.3-212A17 17 0 0 1-97-204.1Z'

const MARK_VERTEX = `#version 300 es
void main() {
  vec2 p = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.);
  gl_Position = vec4(p, 0., 1.);
}`

const MARK_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D uShape;
uniform vec2 uRes, uOff;
uniform float uDist, uNight, uShow;
uniform mat3 uRot;
out vec4 color;

const float EXTENT = ${EXTENT.toFixed(2)};
const float GRID = ${GRID.toFixed(1)};
const float FOCAL = ${FOCAL.toFixed(2)};
const float DEPTH = .29;
const float ROUND = .045;
const vec3 GLACIER = vec3(.283, .665, 1.);

float shape(vec2 p) {
  vec2 c = clamp(p, -EXTENT + .03, EXTENT - .03);
  vec2 t = (c / EXTENT * .5 + .5) * GRID - .5;
  vec2 i = floor(t), f = t - i, g = 1. - f;
  vec2 w0 = g * g * g / 6., w1 = (3. * f * f * f - 6. * f * f + 4.) / 6., w3 = f * f * f / 6.;
  vec2 w2 = 1. - w0 - w1 - w3, a = w0 + w1, b = w2 + w3;
  vec2 u = (i - .5 + w1 / a) / GRID, v = (i + 1.5 + w3 / b) / GRID;
  return a.y * (a.x * texture(uShape, u).r + b.x * texture(uShape, vec2(v.x, u.y)).r)
    + b.y * (a.x * texture(uShape, vec2(u.x, v.y)).r + b.x * texture(uShape, v).r)
    + length(p - c);
}

float map(vec3 p) {
  vec2 w = vec2(shape(p.xy), abs(p.z) - DEPTH) + ROUND;
  return min(max(w.x, w.y), 0.) + length(max(w, 0.)) - ROUND;
}

vec3 normal(vec3 p) {
  const vec2 e = vec2(1, -1) * .0025;
  return normalize(
    e.xyy * map(p + e.xyy) + e.yyx * map(p + e.yyx) + e.yxy * map(p + e.yxy) + e.xxx * map(p + e.xxx)
  );
}

float shadow(vec3 p, vec3 l) {
  float r = 1., t = .05;
  for (int i = 0; i < 20; i++) {
    float d = map(p + l * t);
    r = min(r, 5. * d / t);
    t += clamp(d, .03, .2);
    if (r < .01 || t > 2.4) break;
  }
  return smoothstep(0., 1., r);
}

float occlusion(vec3 p, vec3 n) {
  float o = 0., w = 1.;
  for (float i = 1.; i < 5.5; i++) {
    float h = i * .06;
    o += (h - min(map(p + n * h), h)) * w;
    w *= .72;
  }
  return clamp(1. - o * 1.3, 0., 1.);
}

float lobe(vec3 r, vec3 at, float wide, float tight) {
  return smoothstep(wide, tight, dot(r, normalize(at)));
}

vec3 studio(vec3 r) {
  vec3 light = vec3(1., .99, .97) * lobe(r, vec3(-.62, .7, .42), .7, .93) * 1.5;
  light += vec3(.9, .96, 1.) * lobe(r, vec3(.1, 1., -.1), .62, .98) * .9;
  light += GLACIER * lobe(r, vec3(-1., -.05, -.35), .5, .95) * 1.1;
  light += GLACIER * lobe(r, vec3(1., .1, -.4), .5, .95) * 1.1;
  return light + mix(vec3(.02, .035, .05), vec3(.1, .13, .16), smoothstep(-.8, .9, r.y));
}

void main() {
  vec2 uv = (gl_FragCoord.xy * 2. - uRes) / uRes.y - uOff;
  vec3 ro = uRot * vec3(0, 0, uDist);
  vec3 rd = uRot * normalize(vec3(uv, -FOCAL));
  color = vec4(0);

  float b = dot(ro, rd), h = b * b - dot(ro, ro) + 2.3;
  if (h < 0.) return;
  float t = -b - sqrt(h), to = -b + sqrt(h);
  float pixel = 2. / (uRes.y * FOCAL), near = 1e3, best = t;
  bool hit = false;
  for (int i = 0; i < 96; i++) {
    float d = map(ro + rd * t);
    float ratio = d / (pixel * t);
    if (ratio < near) { near = ratio; best = t; }
    if (d < .0004) { hit = true; break; }
    t += d;
    if (t > to) break;
  }
  float cover = hit ? 1. : 1. - smoothstep(0., 1.4, near);
  if (cover < .004) return;

  vec3 p = ro + rd * best, n = normal(p);
  vec3 up = n * uRot, bounce = reflect(rd, n) * uRot;
  vec3 l = uRot * normalize(vec3(-.55, .75, .62));
  float ndv = clamp(-dot(rd, n), 0., 1.);
  float rim = pow(1. - ndv, 3.);
  float fresnel = .05 + .95 * pow(1. - ndv, 5.);
  float ao = occlusion(p, n);
  float lit = max(dot(n, l), 0.) * shadow(p + n * .006, l);
  vec3 room = studio(bounce) * ao;

  vec3 ink = vec3(.0035, .0038, .0045) * (1. + lit) + room * (.013 + fresnel * .36) + GLACIER * rim * ao * .08;
  vec3 snow = vec3(.86, .87, .89) * (lit * .72 + ao * mix(vec3(.13, .2, .28), vec3(.62, .65, .69), smoothstep(.2, 1., up.z)))
    + room * fresnel * .5;
  vec3 col = mix(ink, snow, uNight);

  col = pow(clamp(col, 0., 1.), vec3(1. / 2.2));
  col += (fract(sin(dot(gl_FragCoord.xy, vec2(12.99, 78.23))) * 43758.5) - .5) / 255.;
  color = vec4(col, 1.) * cover * uShow;
}`

const SNOW_VERTEX = `#version 300 es
in vec4 seed;
uniform vec3 uSnow;
uniform float uRatio;
out float vAlpha;
flat out float vEdge, vKind;
flat out mat2 vSpin;

mat2 turn(float a) {
  return mat2(cos(a), sin(a), -sin(a), cos(a));
}

void main() {
  float z = seed.z * seed.z;
  float fall = uSnow.x * mix(.006, .016, z) + uSnow.y * mix(.04, .2, z);
  float sway = sin(uSnow.x * .25 + seed.w * 40.) * .008;
  vec2 p = fract(vec2(seed.x + sway, seed.y - fall)) * 1.06 - .03;
  float size = mix(9., 19., z);
  float tilt = 1. + .22 * (.5 + .5 * sin(uSnow.x * .3 + seed.x * 30.));
  gl_Position = vec4(p * 2. - 1., 0., 1.);
  gl_PointSize = uRatio * size;
  vEdge = 1.1 / size;
  vKind = size < 11. ? 2. : step(.5, fract(seed.w * 13.));
  vSpin = turn(seed.w * 6.28 + uSnow.x * mix(-.12, .12, seed.x)) * mat2(1., 0., 0., tilt) * turn(seed.x * 6.28);
  vAlpha = mix(.55, 1., z) * uSnow.z;
}`

const SNOW_FRAGMENT = `#version 300 es
precision highp float;
uniform vec3 uFlake;
in float vAlpha;
flat in float vEdge, vKind;
flat in mat2 vSpin;
out vec4 color;

float needle(vec2 p, float x, vec2 d, float l, float w) {
  p.x -= x;
  float t = clamp(dot(p, d), 0., l);
  return length(p - d * t) - w * (1. - .8 * t / l);
}

void main() {
  const vec2 ARM = vec2(1., 0.), BRANCH = vec2(.5, .866);
  vec2 p = vSpin * (gl_PointCoord * 2. - 1.) * 1.08;
  float a = mod(atan(p.y, p.x) + .5236, 1.0472) - .5236;
  vec2 q = length(p) * vec2(cos(a), abs(sin(a)));
  float core = dot(q, vec2(.866, .5));
  float d;
  if (vKind < .5) {
    d = min(needle(q, 0., ARM, .94, .075), core - .13);
    d = min(d, needle(q, .32, BRANCH, .24, .05));
    d = min(d, needle(q, .58, BRANCH, .3, .055));
  } else if (vKind < 1.5) {
    d = min(needle(q, 0., ARM, .94, .09), core - .22);
    d = min(d, needle(q, .5, BRANCH, .34, .06));
  } else {
    d = min(needle(q, 0., ARM, .94, .1), core - .16);
    d = min(d, needle(q, .52, BRANCH, .28, .07));
  }
  float c = vAlpha * smoothstep(vEdge, -vEdge * .4, d);
  color = vec4(uFlake * c, c);
}`

const clamp = (v: number, a = 0, b = 1) => Math.min(b, Math.max(a, v))
const mix = (a: number, b: number, t: number) => a + (b - a) * t

function outline() {
  const node = document.createElementNS('http://www.w3.org/2000/svg', 'path')
  node.setAttribute('d', MARK)
  const total = node.getTotalLength()
  return Array.from({ length: 260 }, (_, i) => {
    const p = node.getPointAtLength((total * i) / 260)
    return [p.x / UNIT, -p.y / UNIT]
  })
}

function distance(points: number[][], x: number, y: number) {
  let best = Infinity
  let inside = false
  for (let i = 0, j = points.length - 1; i < points.length; j = i++) {
    const [ax, ay] = points[i]
    const [bx, by] = points[j]
    const ex = bx - ax
    const ey = by - ay
    const t = clamp(((x - ax) * ex + (y - ay) * ey) / (ex * ex + ey * ey || 1))
    best = Math.min(best, (x - ax - ex * t) ** 2 + (y - ay - ey * t) ** 2)
    if (ay > y !== by > y && x < (ex * (y - ay)) / ey + ax) inside = !inside
  }
  return Math.sqrt(best) * (inside ? -1 : 1)
}

function soften(data: Float32Array, step: number, across: number) {
  const reach = Math.ceil(SOFTNESS * 3)
  const weights = Array.from({ length: reach * 2 + 1 }, (_, i) => Math.exp(-((i - reach) ** 2) / (2 * SOFTNESS ** 2)))
  const sum = weights.reduce((a, b) => a + b)
  const out = new Float32Array(data.length)
  for (let row = 0; row < GRID; row++) {
    for (let i = 0; i < GRID; i++) {
      let v = 0
      for (let k = -reach; k <= reach; k++) {
        v += data[row * across + clamp(i + k, 0, GRID - 1) * step] * weights[k + reach]
      }
      out[row * across + i * step] = v / sum
    }
  }
  return out
}

function roundedMark() {
  const points = outline()
  const data = new Float32Array(GRID * GRID)
  for (let j = 0; j < GRID; j++) {
    for (let i = 0; i < GRID; i++) {
      const x = (((i + 0.5) / GRID) * 2 - 1) * EXTENT
      const y = (((j + 0.5) / GRID) * 2 - 1) * EXTENT
      data[j * GRID + i] = distance(points, x, y)
    }
  }
  return soften(soften(data, 1, GRID), GRID, 1)
}

function program(gl: WebGL2RenderingContext, vertex: string, fragment: string) {
  const p = gl.createProgram()!
  for (const [type, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment]
  ] as const) {
    const s = gl.createShader(type)!
    gl.shaderSource(s, source)
    gl.compileShader(s)
    gl.attachShader(p, s)
  }
  gl.linkProgram(p)
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p) || 'link')
  return { p, at: (name: string) => gl.getUniformLocation(p, name) }
}

type View = {
  time: number
  turn: number
  show: number
  night: number
  ratio: number
  x: number
  y: number
  far: number
}

function renderer(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext('webgl2', { alpha: true, antialias: false, premultipliedAlpha: true })
  if (!gl) return null
  const mark = program(gl, MARK_VERTEX, MARK_FRAGMENT)
  const snow = program(gl, SNOW_VERTEX, SNOW_FRAGMENT)
  const m = Object.fromEntries(
    ['uRes', 'uOff', 'uDist', 'uNight', 'uShow', 'uRot'].map((n) => [n, mark.at(n)])
  )
  const f = Object.fromEntries(['uSnow', 'uRatio', 'uFlake'].map((n) => [n, snow.at(n)]))

  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture())
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.R16F, GRID, GRID, 0, gl.RED, gl.FLOAT, roundedMark())
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)

  const flakes = gl.createVertexArray()
  const empty = gl.createVertexArray()
  gl.bindVertexArray(flakes)
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer())
  gl.bufferData(gl.ARRAY_BUFFER, Float32Array.from({ length: FLAKES * 4 }, Math.random), gl.STATIC_DRAW)
  const seed = gl.getAttribLocation(snow.p, 'seed')
  gl.enableVertexAttribArray(seed)
  gl.vertexAttribPointer(seed, 4, gl.FLOAT, false, 0, 0)
  gl.enable(gl.BLEND)
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA)

  return {
    gl,
    draw({ time, turn, show, night, ratio, x, y, far }: View) {
      const { width, height } = canvas
      const yaw = mix(-0.5, 0.85, turn)
      const pitch = mix(0.1, 0.3, turn)
      const [cy, sy, cp, sp] = [Math.cos(yaw), Math.sin(yaw), Math.cos(pitch), Math.sin(pitch)]
      gl.viewport(0, 0, width, height)
      gl.clearColor(0, 0, 0, 0)
      gl.clear(gl.COLOR_BUFFER_BIT)

      gl.useProgram(mark.p)
      gl.bindVertexArray(empty)
      gl.uniform2f(m.uRes, width, height)
      gl.uniform2f(m.uOff, x, y - turn * 0.16)
      gl.uniform1f(m.uDist, far)
      gl.uniform1f(m.uNight, night)
      gl.uniform1f(m.uShow, show)
      gl.uniformMatrix3fv(m.uRot, false, [cy, 0, -sy, -sy * sp, cp, -cy * sp, sy * cp, sp, cy * cp])
      gl.drawArrays(gl.TRIANGLES, 0, 3)

      gl.useProgram(snow.p)
      gl.bindVertexArray(flakes)
      gl.uniform1f(f.uRatio, ratio)
      gl.uniform3f(f.uSnow, time, turn, mix(0.62, 0.5, night))
      gl.uniform3f(f.uFlake, mix(0.77, 0.94, night), mix(0.89, 0.98, night), mix(0.97, 1, night))
      gl.drawArrays(gl.POINTS, 0, Math.round(FLAKES * clamp((canvas.width * canvas.height) / (ratio * ratio * 1.2e6), 0.4, 1)))
    }
  }
}

export function start(root: HTMLElement) {
  const canvas = root.querySelector('canvas')!
  const hero = root.querySelector<HTMLElement>('.hero')!
  const title = root.querySelector('h1')!
  const copy = root.querySelector<HTMLElement>('.copy')!
  const parts = [...root.querySelectorAll<HTMLElement>('.parts li')]
  const scrub = root.querySelector<HTMLElement>('.scrub')!
  const wordmark = root.querySelector<SVGElement>('.wordmark')!
  const calm = matchMedia('(prefers-reduced-motion: reduce)').matches

  let view: ReturnType<typeof renderer> = null
  try {
    view = renderer(canvas)
  } catch (error) {
    console.warn(error)
  }
  root.classList.add(view ? 'has-scene' : 'no-scene')
  if (!calm) root.classList.add('moves')

  const abort = new AbortController()
  const { signal } = abort
  const dark = () => (document.documentElement.classList.contains('dark') ? 1 : 0)

  let ratio = clamp((devicePixelRatio || 1) * 1.5, 1.5, 2.5)
  let target = 0
  let turn = 0
  let night = dark()
  let frame = 0
  let last = 0
  let begun = 0
  let pace = 16

  let place = { x: 0, y: 0, far: 5 }

  const resize = () => {
    const [w, h] = [canvas.clientWidth, canvas.clientHeight]
    canvas.width = Math.round(w * ratio)
    canvas.height = Math.round(h * ratio)
    const words = document.createRange()
    words.selectNodeContents(title)
    const text = words.getBoundingClientRect()
    const beside = w > 860
    const gap = beside ? clamp(w * 0.045, 32, 80) : 20
    const left = beside ? text.right + gap : gap
    const top = (w < 960 ? 0 : 64) + (beside ? h * 0.05 : 12)
    const bottom = beside ? h * 0.95 : copy.offsetTop - 12
    const wide = Math.min(w - gap - left, beside ? text.width * 1.3 : w)
    const tall = Math.min(bottom - top, beside ? h * 0.8 : h)
    place = {
      x: (left + w - gap - w) / h,
      y: 1 - (top + bottom) / h,
      far: Math.max((WIDE * h) / 2 / wide, (TALL * h) / 2 / tall)
    }
  }

  const read = () => {
    const h = innerHeight
    target = clamp(-hero.getBoundingClientRect().top / hero.offsetHeight)
    const text = scrub.getBoundingClientRect()
    scrub.style.setProperty('--p', clamp((h * 0.86 - text.top) / (h * 0.36 + text.height / 2)).toFixed(4))
    const focus = parts.map((e) => {
      const r = e.getBoundingClientRect()
      return Math.abs(r.top + r.height / 2 - h * 0.52)
    })
    const now = focus.indexOf(Math.min(...focus))
    parts.forEach((e, i) => e.classList.toggle('now', i === now))
    const word = wordmark.getBoundingClientRect()
    wordmark.style.setProperty('--rise', clamp((h - word.top) / word.height).toFixed(4))
  }

  const still = () => view?.draw({ time: 0, turn: 0, show: 1, night: dark(), ratio, ...place })

  const tick = (now: number) => {
    frame = requestAnimationFrame(tick)
    const dt = Math.min(now - (last || now), 100)
    last = now
    begun ||= now
    turn += (target - turn) * (1 - Math.exp(-dt / 120))
    night += (dark() - night) * (1 - Math.exp(-dt / 160))
    if (target >= 1) return
    pace += (dt - pace) * 0.05
    if (now - begun > 2000 && pace > 22 && ratio > 1) {
      ratio = Math.max(1, ratio * 0.8)
      pace = 16
      resize()
    }
    view?.draw({ time: now / 1000, turn, show: 1 - (1 - clamp((now - begun) / 1100)) ** 3, night, ratio, ...place })
  }

  resize()
  document.fonts.ready.then(() => {
    if (signal.aborted) return
    resize()
    if (calm) still()
  })
  const sizes = new ResizeObserver(() => {
    resize()
    calm ? still() : read()
  })
  sizes.observe(canvas)
  const themes = new MutationObserver(() => calm && still())
  themes.observe(document.documentElement, { attributes: true, attributeFilter: ['class'] })
  if (calm) {
    still()
  } else {
    read()
    turn = target
    addEventListener('scroll', read, { passive: true, signal })
    if (view) frame = requestAnimationFrame(tick)
  }

  return () => {
    cancelAnimationFrame(frame)
    abort.abort()
    sizes.disconnect()
    themes.disconnect()
    view?.gl.getExtension('WEBGL_lose_context')?.loseContext()
  }
}
