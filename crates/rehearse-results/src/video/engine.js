(function () {
  'use strict';
  const S = JSON.parse(document.getElementById('storyboard').textContent);
  const W = S.width, H = S.height, L = S.look || {};
  const rendering = location.hash === '#render';
  if (rendering) document.documentElement.classList.add('render');
  const $ = (id) => document.getElementById(id);
  const stage = $('stage'), camera = $('camera'), tilt = $('tilt'), device = $('device'), screen = $('screen'),
    marks = $('marks'), glow = $('glow'), ripple = $('ripple'), pointer = $('pointer'), callout = $('callout'),
    spot = $('spot'), world = $('world'), caption = $('caption'), title = $('title'), end = $('end'),
    progress = $('progress'), chrome = $('chrome');

  // Numbers, and how things move.
  const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
  const lerp = (a, b, x) => a + (b - a) * x;
  const span = (t, a, b) => (b <= a ? (t >= b ? 1 : 0) : clamp((t - a) / (b - a), 0, 1));
  const smooth = (x) => { x = clamp(x, 0, 1); return x < .5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2; };
  const out = (x) => 1 - Math.pow(1 - clamp(x, 0, 1), 3);
  const bounce = (x, by) => { x = clamp(x, 0, 1) - 1; return 1 + (by + 1) * x * x * x + by * x * x; };

  // The stage, and the composition's own attributes.
  const U = Math.min(W, H) / 100; // a unit: one hundredth of the shorter side
  Object.assign(stage.style, { width: W + 'px', height: H + 'px' });
  Object.assign(stage.dataset, { width: W, height: H, fps: S.fps, duration: S.total, start: 0 });
  const set = (name, value) => stage.style.setProperty(name, value);
  set('--u', U + 'px');
  if (L.accent) set('--accent', L.accent);
  if (L.font) set('--font', L.font);
  const css = getComputedStyle(stage);
  const word = (name, or) => css.getPropertyValue(name).trim() || or;
  const number = (name, or) => { const v = parseFloat(css.getPropertyValue(name)); return Number.isFinite(v) ? v : or; };
  // How light a colour is, 0 to 1: words on it are dark or light by that.
  const light = (hex) => {
    const m = /^#([0-9a-f]{6})$/i.exec(hex || '');
    if (!m) return null;
    const [r, g, b] = [0, 2, 4].map((i) => Math.pow(parseInt(m[1].slice(i, i + 2), 16) / 255, 2.2));
    return .2126 * r + .7152 * g + .0722 * b;
  };
  const behind = light(L.background);
  const theme = L.theme || (behind === null ? word('--theme', 'light') : behind < .35 ? 'dark' : 'light');
  stage.classList.add(theme, W > H * 1.1 ? 'wide' : H > W * 1.1 ? 'tall' : 'square');
  if ((light(word('--accent', '')) ?? 0) > .5) set('--on-accent', '#14161c');
  if (L.background) {
    stage.classList.add('own-background');
    if (!L.background.startsWith('#')) stage.classList.add('own-picture');
    stage.style.background = L.background.startsWith('#') ? L.background : `center / cover url("${L.background}")`;
  }
  const MOVE = number('--move', .72), ZOOM = number('--zoom', 2), SPRING = number('--spring', 0),
    TILT = number('--tilt', 0), FLOAT = number('--float', 0),
    SCREENS = word('--screens', 'fade'), WORDS_IN = word('--words-in', 'rise');
  const move = (x) => (SPRING > 0 ? bounce(x, SPRING) : smooth(x));
  const [CHANGE, TOUCH] = [.36, .2]; // seconds a new screen takes to come in, and a change to a part of one

  // The device: which, and the room it has beside the words.
  const steps = S.steps;
  const [iw, ih] = (steps.find((s) => s.size) || { size: [1080, 1920] }).size;
  const portrait = ih > iw * 1.15;
  const byPlatform = { web: 'browser', windows: 'window', macos: 'window', linux: 'window' };
  const frame = L.frame && L.frame !== 'auto' ? L.frame : portrait ? 'phone' : byPlatform[S.platform]
    || (S.platform ? 'phone' : 'browser');
  const kind = L.pointer && L.pointer !== 'auto' ? L.pointer : portrait ? 'finger' : 'cursor';
  const C = L.captions || {};
  const words = C.at && C.at !== 'auto' ? C.at : portrait && W > H * 1.2 ? 'side' : 'bottom';
  stage.classList.add('cap-' + words);
  const design = C.style || word('--captions', 'own');
  if (design !== 'own') stage.classList.add('set', 'set-' + design);
  if (C.count != null) stage.classList.add(C.count ? 'count' : 'no-count');
  // Larger words take more of the height.
  const ROOM = number('--room', .2) * Math.max(1, C.size || 1);
  const area = words === 'side' ? [.47 * W, .06 * H, .955 * W, .94 * H]
    : words === 'top' ? [.05 * W, (ROOM + .01) * H, .95 * W, .95 * H]
    : words === 'none' ? [.05 * W, .06 * H, .95 * W, .94 * H]
    : [.05 * W, .055 * H, .95 * W, (1 - ROOM - .005) * H];
  const [ax, ay] = [(area[0] + area[2]) / 2, (area[1] + area[3]) / 2];
  const [aw, ah] = [area[2] - area[0], area[3] - area[1]];
  const bar = frame === 'browser' ? Math.round(U * 4.2) : frame === 'window' ? Math.round(U * 3.6) : 0;
  const bezel = frame === 'phone' ? Math.round(U * 1.3) : 0;
  const scale = Math.min((aw - 2 * bezel) / iw, (ah - bar - 2 * bezel) / ih);
  const sw = Math.round(iw * scale), sh = Math.round(ih * scale);
  const dw = sw + 2 * bezel, dh = sh + bar + 2 * bezel;
  const dx = Math.round(ax - dw / 2), dy = Math.round(ay - dh / 2);
  const sx = dx + bezel, sy = dy + bar + bezel;
  const round = frame === 'phone' ? U * 5 : U * 1.5;
  device.className = frame + (S.platform ? ' ' + S.platform : '');
  set('--device', dw + 'px');
  Object.assign(device.style, { left: dx + 'px', top: dy + 'px', width: dw + 'px', height: dh + 'px', borderRadius: round + 'px' });
  Object.assign(screen.style, { left: bezel + 'px', top: bezel + bar + 'px', width: sw + 'px', height: sh + 'px',
    borderRadius: frame === 'phone' ? round - bezel + 'px' : bar ? `0 0 ${round}px ${round}px` : round + 'px' });
  tilt.style.transformOrigin = `${ax}px ${ay}px`;
  if (bar) {
    chrome.style.height = bar + 'px';
    chrome.style.borderRadius = `${round}px ${round}px 0 0`;
    const dots = '<i style="background:#ff5f57"></i><i style="background:#febc2e"></i><i style="background:#28c840"></i>';
    const buttons = '<svg viewBox="0 0 96 20" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M3 10h13M43 4h12v12H43zM81 4l12 12M93 4L81 16"/></svg>';
    if (frame === 'browser') chrome.innerHTML = dots + '<div class="pill"></div>' + '<i></i>'.repeat(3);
    else chrome.innerHTML = S.platform === 'macos' ? dots : '<div class="name"></div>' + buttons;
  } else chrome.style.display = 'none';

  // Every picture made at once and decoded before anything is drawn.
  const loads = [];
  const pictures = [];
  for (const s of steps) {
    for (const which of ['before', 'after']) {
      if (!s[which]) continue;
      const img = new Image();
      img.src = s[which];
      img.alt = '';
      world.append(img);
      s[which + 'Img'] = img;
      pictures.push(img);
      loads.push(img.decode().catch(() => {}));
    }
  }
  // A style's own fonts are asked for here: by themselves they would load once words are drawn in them, too late for the first frame.
  for (const face of document.fonts) loads.push(face.load().catch(() => {}));
  loads.push(document.fonts.ready);

  // Words, each its own box when they come one by one.
  const each = (el) => {
    const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT), texts = [];
    while (walk.nextNode()) texts.push(walk.currentNode);
    const boxes = [];
    for (const t of texts) {
      // Words made bold come as one: a style may have put a box around them.
      const bold = t.parentElement.closest('strong');
      if (bold) { bold.classList.add('x', 'whole'); boxes.push(bold); continue; }
      const parts = document.createDocumentFragment();
      for (const w of t.data.split(/(\s+)/)) {
        if (!w) continue;
        if (/^\s+$/.test(w)) { parts.append(w); continue; }
        const x = document.createElement('span');
        x.className = 'x'; x.textContent = w;
        parts.append(x); boxes.push(x);
      }
      // What follows bold words with no space, a comma say, starts no line by itself.
      const after = t.previousSibling, next = parts.firstChild;
      if (after && after.nodeName === 'STRONG' && next && next.className === 'x') {
        const both = document.createElement('span');
        both.style.whiteSpace = 'nowrap';
        after.replaceWith(both);
        both.append(after, next);
      }
      t.replaceWith(parts);
    }
    return boxes;
  };
  const oneByOne = (boxes, t, from, apart) => boxes.forEach((x, i) => {
    const k = span(t, from + i * apart, from + i * apart + .4);
    x.style.opacity = out(k);
    x.style.transform = `translateY(${(1 - (SPRING > 0 ? bounce(k, SPRING) : out(k))) * .55}em)`;
  });

  // Cards.
  title.innerHTML = '<div class="bar"></div><h1></h1>' + (S.intro ? '<p></p>' : '');
  if (L.logo) {
    const logo = new Image();
    logo.className = 'logo'; logo.src = L.logo; logo.alt = '';
    title.prepend(logo);
    loads.push(logo.decode().catch(() => {}));
  }
  title.querySelector('h1').textContent = S.title;
  if (S.intro) title.querySelector('p').innerHTML = S.intro;
  const titleWords = each(title.querySelector('h1'));
  end.innerHTML = '<div class="done"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.8" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5" pathLength="1" stroke-dasharray="1"/></svg></div>' + (S.done ? '<h1></h1>' : '') + '<p></p>';
  if (S.done) end.querySelector('h1').textContent = S.done;
  end.querySelector('p').textContent = S.title;
  const tick = end.querySelector('path'), badge = end.querySelector('.done');
  progress.innerHTML = steps.map((s) => `<i style="flex-grow:${s.dur}"><b></b></i>`).join('');
  const bars = [...progress.querySelectorAll('b')];

  // The pointer.
  pointer.className = kind;
  if (kind === 'finger') pointer.innerHTML = '<i></i>';
  if (kind === 'cursor') pointer.innerHTML = '<svg viewBox="0 0 24 24"><path d="M4 2l15 10.5-6.6 1.4 3.9 7.3-3 1.6-3.9-7.4L4 20z" fill="#fff" stroke="#14161c" stroke-width="1.3" stroke-linejoin="round"/></svg>';
  if (kind === 'none') pointer.style.display = 'none';

  // The camera. The device stays in its place and the screen comes closer inside it, so the design
  // around is always in view; a phone beside its words has the room to grow, and does that first.
  // A view: the screen's scale `z` and move `x, y` inside the device, the device's own, and how much it leans.
  const GROWS = portrait && words === 'side' ? clamp(aw / dw, 1, 1.35) : 1;
  const wide = { x: 0, y: 0, z: 1, X: 0, Y: 0, Z: 1, lean: .5 };
  const look = (cx, cy, z) => {
    const Z = Math.min(z, GROWS), in_ = z / Z;
    // The element in the middle, as far as the screen reaches: never past its edges.
    const x = clamp(sw / 2 - (cx - sx) * in_, sw - sw * in_, 0), y = clamp(sh / 2 - (cy - sy) * in_, sh - sh * in_, 0);
    // The grown device moves up or down for what is still off the stage.
    const at = sy + y + (cy - sy) * in_, over = Math.max(0, (dh * Z - ah) / 2);
    return { x, y, z: in_, X: ax - ax * Z, Y: ay - ay * Z + clamp((ay - at) * Z, -over, over), Z, lean: clamp(.5 - (z - 1), 0, .5) };
  };
  // A picture fills the screen, however fine it is: a place in one is told by its own size.
  const sizeOf = (s) => s.size || [iw, ih];
  const box = (r, [w, h]) => ({ x: sx + r.x * sw / w, y: sy + r.y * sh / h, w: r.width * sw / w, h: r.height * sh / h });
  // Where a box of the wide view is in this one, on the device's layer.
  const seen = (b, v) => ({ x: sx + (b.x - sx) * v.z + v.x, y: sy + (b.y - sy) * v.z + v.y, w: b.w * v.z, h: b.h * v.z });
  // A picture is shown at most a little past its own pixels: closer than that is only blur.
  const near = (b, share, [w]) => clamp(Math.min(share * sw / b.w, share * sh / b.h), GROWS, Math.max(GROWS, Math.min(ZOOM, 1.25 * w / sw)));
  const sees = (v, b) => {
    const e = seen(b, v);
    return e.x >= sx - 1 && e.y >= sy - 1 && e.x + e.w <= sx + sw + 1 && e.y + e.h <= sy + sh + 1;
  };
  const first = steps.length ? steps[0].start : S.total - S.endCard;
  const endAt = S.total - S.endCard;
  const cover = stage.classList.contains('tall') ? { px: .5 * W, py: .82 * H, z: .96 }
    : { px: (portrait ? .75 : .86) * W, py: .53 * H, z: portrait ? 1 : 1.04 };
  const atTitle = { ...wide, X: cover.px - ax * cover.z, Y: cover.py - ay * cover.z, Z: cover.z, lean: 1.4 };
  const start = S.titleCard ? atTitle : wide;
  const keys = [{ t: -1, d: .001, from: start, to: start }];
  const viewAt = (t) => {
    let k = keys[0];
    for (const x of keys) if (t >= x.t) k = x;
    const p = (t - k.t) / k.d, m = move(p), e = smooth(p), v = {};
    for (const n in wide) v[n] = lerp(k.from[n], k.to[n], n === 'lean' ? e : m);
    // A springy move overshoots: still never past the screen's edges.
    v.z = Math.max(v.z, 1);
    v.x = clamp(v.x, sw - sw * v.z, 0); v.y = clamp(v.y, sh - sh * v.z, 0);
    return v;
  };
  const go = (t, to, d) => {
    const from = viewAt(t);
    if (Object.keys(wide).some((n) => Math.abs(from[n] - to[n]) > (n.length > 1 || /z/i.test(n) ? .01 : 2))) keys.push({ t, d, from, to });
  };
  // The pointer's way: from one element to the next, each where it is in the picture.
  let last = [sx + sw * .72, sy + sh * 1.08];
  for (const s of steps) {
    s.at = s.start + s.act;
    s.until = s.start + s.dur;
    s.swap = s.change == null ? null : s.start + s.change;
    let to = wide;
    if (s.rect) {
      const b = s.box = box(s.rect, sizeOf(s));
      // An element larger than the screen (a list) is pointed at where it shows.
      const l = clamp(b.x, sx, sx + sw), r = clamp(b.x + b.w, sx, sx + sw), t = clamp(b.y, sy, sy + sh), u = clamp(b.y + b.h, sy, sy + sh);
      s.point = [(l + r) / 2, (t + u) / 2];
      const z = s.zoom == null ? near(b, .4, sizeOf(s)) : s.zoom;
      if (z > 1.1) to = look(s.point[0], s.point[1], z);
      s.from = last;
      last = s.point;
    }
    go(s.start, to, Math.min(MOVE, s.act));
    if (s.swap == null) continue;
    if (s.newScreen) go(s.swap, wide, MOVE);
    else if (s.area) {
      // What the step changed is the point of it: out as far as shows it, if it doesn't.
      const b = box(s.area, sizeOf(s));
      if (!sees(viewAt(s.until), b)) go(s.swap, look(b.x + b.w / 2, b.y + b.h / 2, near(b, .8, sizeOf(s))), MOVE);
    }
  }

  // The caption's words, set when its step comes.
  let captionFor = -1, captionWords = [], typedTall = 0;
  const setCaption = (i) => {
    if (captionFor === i) return;
    captionFor = i;
    const s = steps[i];
    const who = s.app ? `<span class="who">${s.app}</span>` : '';
    const typed = s.typed != null ? '<span class="grow"><span class="typed"><span class="t"></span><span class="caret"></span><span class="rest"></span></span></span>' : '';
    const note = s.note ? `<span class="note">${s.note}</span>` : '';
    caption.innerHTML = `<div class="n">${s.n}<i> / ${steps.length}</i></div><div class="w">${who}<span class="say">${s.words}</span>${typed}${note}</div>`;
    // Set smaller where its room is too low for all it says.
    let size = C.size || 1;
    const most = words === 'side' ? .92 * H : ROOM * H - 2.4 * U;
    caption.style.setProperty('--words', size);
    for (let n = 0; n < 4 && caption.offsetHeight > most; n++) {
      size *= Math.max(.5, Math.min(.97, most / caption.offsetHeight));
      caption.style.setProperty('--words', size);
    }
    captionWords = WORDS_IN === 'words' ? each(caption.querySelector('.say')) : [];
    if (s.typed != null) {
      caption.querySelector('.rest').textContent = s.typed;
      typedTall = caption.querySelector('.grow').offsetHeight;
    }
  };
  const captionAt = words === 'side' ? 'translateY(-50%)' : 'translate(-50%, -50%)';
  if (words === 'bottom') caption.style.top = (1 - ROOM / 2) * 100 + '%';
  if (words === 'top') caption.style.top = ROOM / 2 * 100 + '%';

  // Where a callout goes: the side of its element on which it hides the least of the picture, told by
  // `busy`, and none of the caption. A side is chosen for the camera's place when the step acts, and kept.
  const free = [2 * U, 2 * U, W - 2 * U, H - 2 * U];
  if (words === 'side') free[0] = .46 * W;
  if (words === 'bottom') free[3] = (1 - ROOM) * H;
  if (words === 'top') free[1] = ROOM * H;
  const GAP = U * 2.2;
  const callouts = new Map();
  const place = (s, i) => {
    if (callouts.has(i)) return callouts.get(i);
    const v = viewAt(s.at), [w, h] = [callout.offsetWidth, callout.offsetHeight];
    const X = (x) => (sx + (x - sx) * v.z + v.x) * v.Z + v.X, Y = (y) => (sy + (y - sy) * v.z + v.y) * v.Z + v.Y;
    const [px, py] = [X(s.point[0]), Y(s.point[1])];
    const [l, t, r, u] = [X(s.box.x), Y(s.box.y), X(s.box.x + s.box.w), Y(s.box.y + s.box.h)];
    // What it would hide at x, y: 0 nothing, 9 text throughout.
    const hides = (x, y) => {
      const map = s.busy;
      if (!map || !map.length) return 0;
      const cw = (X(sx + sw) - X(sx)) / map[0].length, ch = (Y(sy + sh) - Y(sy)) / map.length;
      let sum = 0;
      map.forEach((row, j) => [...row].forEach((d, n) => {
        const [a, b] = [X(sx) + n * cw, Y(sy) + j * ch];
        sum += d * Math.max(0, Math.min(x + w, a + cw) - Math.max(x, a)) * Math.max(0, Math.min(y + h, b + ch) - Math.max(y, b));
      }));
      return sum / (w * h);
    };
    const beyond = (x, y) => 1 - Math.max(0, Math.min(x + w, free[2]) - Math.max(x, free[0])) * Math.max(0, Math.min(y + h, free[3]) - Math.max(y, free[1])) / (w * h);
    const within = (x, a, b) => clamp(x, a, Math.max(a, b));
    let best = null;
    // The first is the best of two that are as good: over it, in the middle.
    const offer = (side, x, y, less) => {
      const cost = hides(x, y) + 40 * beyond(x, y) + less;
      if (!best || cost < best.cost - .01) best = { side, x, y, cost };
    };
    for (const [side, y] of [['above', t - h - GAP], ['below', u + GAP]]) {
      for (const share of [.5, .16, .84]) offer(side, within(px - share * w, free[0], free[2] - w), y, share === .5 ? 0 : .4);
    }
    for (const [side, x] of [['right', r + GAP], ['left', l - w - GAP]]) offer(side, x, within(py - h / 2, free[1], free[3] - h), .6);
    // Its arrow, along its edge, stays on the element's middle.
    const tip = best.side === 'above' || best.side === 'below' ? clamp(px - best.x, U * 3, w - U * 3) : clamp(py - best.y, U * 1.6, h - U * 1.6);
    callouts.set(i, { side: best.side, tip, w, h });
    return callouts.get(i);
  };

  // The frame at time t: every element placed for that moment, nothing kept from the last.
  function seek(t) {
    t = clamp(t, 0, S.total);
    set('--t', t);
    const none = [title, end, caption, glow, ripple, pointer, callout, spot];
    for (const e of none) e.style.opacity = 0;
    for (const p of pictures) { p.style.opacity = 0; p.style.transform = ''; p.style.filter = ''; }
    steps.forEach((s, i) => { bars[i].style.width = span(t, s.start, s.until) * 100 + '%'; });
    progress.style.opacity = S.titleCard ? span(t, first - .3, first + .2) * (1 - span(t, endAt, endAt + .3)) : 1;

    // The title card.
    const tc = S.titleCard;
    if (tc && t < tc + .3) {
      title.style.opacity = 1 - smooth(span(t, tc - .35, tc + .05));
      title.style.transform = `translateX(${-smooth(span(t, tc - .35, tc + .1)) * 4 * U}px)`;
      oneByOne(titleWords, t, .15, WORDS_IN === 'words' ? .07 : .03);
      for (const [q, from] of [['.bar', 0], ['.logo', 0], ['p', .5]]) {
        const e = title.querySelector(q);
        if (e) { e.style.opacity = out(span(t, from, from + .5)); e.style.transform = `translateY(${(1 - out(span(t, from, from + .6))) * 2 * U}px)`; }
      }
    }
    // The end card.
    if (S.endCard > 1 && t >= endAt) {
      const e = t - endAt;
      end.style.opacity = span(e, .1, .4);
      badge.style.transform = `scale(${.4 + .6 * bounce(span(e, .1, .65), Math.max(SPRING, .6) * 1.6)})`;
      tick.style.strokeDashoffset = 1 - smooth(span(e, .35, .8));
      for (const [q, from] of [['h1', .35], ['p', .5]]) {
        const x = end.querySelector(q);
        if (x) { x.style.opacity = out(span(e, from, from + .4)); x.style.transform = `translateY(${(1 - out(span(e, from, from + .5))) * 2.4 * U}px)`; }
      }
    }

    // The device, from the title card on, and the camera.
    const v = viewAt(t), into = tc ? out(span(t, .1, 1)) : out(span(t, 0, .5)), away = smooth(span(t, endAt, endAt + .45));
    camera.style.opacity = into * (1 - away);
    const slide = (1 - into) * (tc ? 9 * U : 0);
    camera.style.transform = `translate(${v.X + slide}px, ${v.Y + away * 5 * U}px) scale(${v.Z})`;
    world.style.transform = `translate(${v.x}px, ${v.y}px) scale(${v.z})`;
    set('--z', v.z * v.Z);
    const k = 1 / v.Z;
    marks.style.setProperty('--k', k);
    const drift = FLOAT * v.lean;
    const turn = -TILT * v.lean + Math.sin(t * .9) * drift, nod = TILT * .4 * v.lean + Math.cos(t * .7) * drift * .6;
    tilt.style.transform = Math.abs(turn) + Math.abs(nod) > .01 ? `perspective(${W * 1.4}px) rotateY(${turn}deg) rotateX(${nod}deg)` : 'none';

    // The step at t, and the time in it.
    let i = -1;
    for (let k = 0; k < steps.length; k++) if (t >= steps[k].start) i = k;
    const s = steps[Math.max(i, 0)];
    if (!s) return;
    const p = i < 0 ? 0 : Math.min(t - s.start, s.dur);
    set('--s', p);

    // The screen: the last one of the step before going over into this one's, then the one after it.
    const prev = i > 0 ? steps[i - 1].afterImg || steps[i - 1].beforeImg : null;
    const came = prev ? span(p, 0, .2) : 1;
    if (prev && came < 1) prev.style.opacity = 1;
    if (s.beforeImg) s.beforeImg.style.opacity = came;
    else if (prev) prev.style.opacity = 1;
    if (s.afterImg && s.change != null && p >= s.change) {
      const how = s.newScreen ? SCREENS : 'fade', a = s.afterImg.style, b = s.beforeImg && s.beforeImg.style;
      const e = smooth(span(p, s.change, s.change + (s.newScreen ? CHANGE : TOUCH)));
      if (how === 'push') {
        const way = s.verb === 'back' ? -1 : 1;
        a.opacity = 1;
        a.transform = `translateX(${(1 - e) * 100 * way}%)`;
        if (b) { b.transform = `translateX(${-e * 30 * way}%)`; b.filter = `brightness(${1 - e * .35})`; }
      } else {
        a.opacity = e;
        if (how === 'zoom') a.transform = `scale(${lerp(1.06, 1, e)})`;
      }
    }
    if (i < 0) return;

    // The caption: in, and out at the step's end.
    setCaption(i);
    const over = t >= endAt;
    const gone = over ? smooth(span(t, endAt, endAt + .25)) : smooth(span(p, s.dur - .18, s.dur));
    const come = out(span(p, .05, .4));
    caption.style.opacity = (captionWords.length ? span(p, .02, .1) : come) * (1 - gone);
    caption.style.transform = `${captionAt} translateY(${captionWords.length ? 0 : (1 - come) * 2.4 * U}px)`;
    if (captionWords.length) oneByOne(captionWords, p, .04, .035);
    const typedIn = caption.querySelector('.typed');
    if (typedIn) {
      const [from, to] = s.typing || [s.act, s.dur];
      const typed = [...s.typed], n = Math.round(typed.length * span(p, from, to));
      caption.querySelector('.grow').style.height = smooth(span(p, from - .5, from - .1)) * typedTall + 'px';
      typedIn.querySelector('.t').textContent = typed.slice(0, n).join('');
      typedIn.querySelector('.rest').textContent = typed.slice(n).join('');
      typedIn.querySelector('.caret').style.opacity = p < to || Math.floor(p * 2) % 2 ? 1 : 0;
    }

    // The pointer keeps its place between steps; a finger is lifted.
    const pressed = s.act, focus = s.focus;
    const at = s.point || last_(i);
    if (at) {
      const lands = s.callout ? s.focus : pressed - .08, leaves = Math.max(.1, lands - .68);
      const g = s.point ? smooth(span(p, leaves, lands)) : 1, from = s.from || at;
      const [vx, vy] = [at[0] - from[0], at[1] - from[1]], arc = Math.sin(Math.PI * g) * .08;
      const on = seen({ x: from[0] + vx * g - vy * arc, y: from[1] + vy * g + vx * arc, w: 0, h: 0 }, v);
      // What it leaves may be out of the camera's view: it waits inside the screen, clear of the edge.
      const inside = (v, a, b) => { const o = Math.max(v - b, a - v, 0), in_ = Math.min(o, 5 * U); return clamp(v, a, b) + (v > b ? -in_ : in_); };
      const px = inside(on.x, sx, sx + sw), py = inside(on.y, sy, sy + sh);
      const push = s.taps ? 1 - .2 * Math.sin(Math.PI * span(p, pressed, pressed + .26)) : 1;
      pointer.style.transform = `translate(${px}px, ${py}px) scale(${k * push})`;
      const begun = steps.findIndex((x) => x.point);
      const shown = kind === 'finger'
        ? (s.point ? span(p, leaves, leaves + .25) * (1 - span(p, (s.typing ? s.typing[1] : pressed) + .25, (s.typing ? s.typing[1] : pressed) + .5)) : 0)
        : i === begun ? span(p, leaves, leaves + .25) : i > begun ? 1 : 0;
      pointer.style.opacity = shown * (1 - gone * (over ? 1 : 0));
    }
    if (!s.box) return;

    // The element, outlined from when the pointer nears it until the screen changes.
    const until = s.change == null ? s.dur - .3 : s.change;
    const lit = smooth(span(p, focus - .15, focus + .2)) * (1 - smooth(span(p, until, until + .25)));
    const pad = Math.min(U * .9, 10) * k, beat = 1 + .5 * Math.sin(Math.PI * span(p, pressed, pressed + .35));
    const b = seen(s.box, v), point = seen({ x: s.point[0], y: s.point[1], w: 0, h: 0 }, v);
    Object.assign(glow.style, { left: b.x - pad * beat + 'px', top: b.y - pad * beat + 'px', width: b.w + 2 * pad * beat + 'px',
      height: b.h + 2 * pad * beat + 'px', borderRadius: Math.min(b.h / 2 + pad, U * 1.4) + 'px', opacity: lit });
    if (s.dim) {
      Object.assign(spot.style, { left: b.x - sx - pad + 'px', top: b.y - sy - pad + 'px', width: b.w + 2 * pad + 'px',
        height: b.h + 2 * pad + 'px', borderRadius: Math.min(b.h / 2 + pad, U * 1.4) + 'px', opacity: lit });
    }
    // The ripple, where the press lands.
    if (s.taps) {
      const q = span(p, pressed + .06, pressed + .62);
      const size = clamp(Math.min(b.w, b.h) * 1.8, U * 6, U * 13) * k * lerp(.3, 1, out(q));
      Object.assign(ripple.style, { width: size + 'px', height: size + 'px', left: point.x - size / 2 + 'px', top: point.y - size / 2 + 'px' });
      ripple.style.opacity = q > 0 && q < 1 ? .9 * (1 - q) : 0;
    }
    // The callout, beside the element.
    if (s.callout) {
      if (callout.dataset.for !== String(i)) { callout.dataset.for = i; callout.innerHTML = s.callout; }
      const { side, tip, w, h } = place(s, i);
      callout.className = side;
      callout.style.setProperty('--tip', tip + 'px');
      // Its corner, and the arrow's point it grows from.
      const [left, top, ox, oy] = side === 'above' ? [point.x - tip * k, b.y - (h + GAP) * k, tip, h]
        : side === 'below' ? [point.x - tip * k, b.y + b.h + GAP * k, tip, 0]
        : side === 'left' ? [b.x - (w + GAP) * k, point.y - tip * k, w, tip]
        : [b.x + b.w + GAP * k, point.y - tip * k, 0, tip];
      const pop = span(p, focus - .05, focus + .35), sized = SPRING > 0 ? bounce(pop, SPRING * 2) : .92 + .08 * out(pop);
      Object.assign(callout.style, { left: left + 'px', top: top + 'px', transformOrigin: '0 0', opacity: span(p, focus - .05, focus + .1) * (1 - smooth(span(p, until + .1, until + .35))) });
      callout.style.transform = `translate(${ox * k * (1 - sized)}px, ${oy * k * (1 - sized)}px) scale(${k * Math.max(sized, .001)})`;
    }
  }
  // Where the pointer was left by the steps before.
  function last_(i) {
    for (let k = i - 1; k >= 0; k--) if (steps[k].point) return steps[k].point;
    return null;
  }

  // The composition's API: for Rehearse's renderer, and for HyperFrames.
  let now = 0;
  window.__seek = (t) => { now = t; seek(t); };
  window.__ready = Promise.all(loads).then(() => { seek(0); });
  window.__timelines = window.__timelines || {};
  window.__timelines.guide = {
    duration: () => S.total, totalDuration: () => S.total,
    time: (t) => { if (t === undefined) return now; window.__seek(t); return window.__timelines.guide; },
    seek: (t) => { window.__seek(t); return window.__timelines.guide; },
    pause: () => window.__timelines.guide, play: () => window.__timelines.guide, paused: () => true,
  };
  if (rendering || !$('controls')) return;

  // The player: the stage fitted to the window, and its controls.
  function fit() {
    const k = Math.min(innerWidth / W, (innerHeight - 70) / H);
    stage.style.transform = `scale(${k})`;
    stage.style.marginRight = (W * k - W) + 'px';
    stage.style.marginBottom = (H * k - H) + 'px';
  }
  addEventListener('resize', fit); fit();
  const play = $('play'), scrub = $('scrub'), clock = $('clock');
  scrub.max = S.total;
  const icon = (on) => play.innerHTML = on
    ? '<svg width="18" height="18" viewBox="0 0 24 24" fill="#fff"><path d="M6 5h4v14H6zM14 5h4v14h-4z"/></svg>'
    : '<svg width="18" height="18" viewBox="0 0 24 24" fill="#fff"><path d="M7 5v14l12-7z"/></svg>';
  const fmt = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
  let playing = false, ticked = 0;
  const sound = S.audio ? new Audio(S.audio) : null;
  // In a page around it (Studio's, where a look is chosen) it says which moment it shows, and shows the one asked for.
  const around = parent !== window ? parent : null;
  function show(t) {
    now = clamp(t, 0, S.total); seek(now); scrub.value = now; clock.textContent = `${fmt(now)} / ${fmt(S.total)}`;
    if (around) around.postMessage({ guide: 'shows', at: now }, '*');
  }
  function tick_(ms) {
    if (!playing) return;
    let t = now + (ms - ticked) / 1000;
    ticked = ms;
    // The sound keeps the time where there is any.
    if (sound && !sound.paused && !sound.ended && Math.abs(sound.currentTime - t) > .05) t = sound.currentTime;
    if (t >= S.total) { show(S.total); stop(); return; }
    show(t); requestAnimationFrame(tick_);
  }
  function stop() { playing = false; icon(false); if (sound) sound.pause(); }
  function toggle() {
    if (playing) { stop(); return; }
    if (now >= S.total) now = 0;
    playing = true; icon(true); ticked = performance.now(); requestAnimationFrame(tick_);
    if (sound) { sound.currentTime = now; sound.play().catch(() => {}); }
  }
  const stops = [0, ...steps.map((s) => s.start), S.total - S.endCard];
  function jump(dir) {
    const i = dir > 0 ? stops.findIndex((m) => m > now + .05) : stops.length - 1 - [...stops].reverse().findIndex((m) => m < now - .05);
    stop(); show(stops[clamp(i, 0, stops.length - 1)] ?? 0);
  }
  play.onclick = toggle; $('prev').onclick = () => jump(-1); $('next').onclick = () => jump(1);
  scrub.oninput = () => { stop(); show(+scrub.value); };
  addEventListener('keydown', (e) => {
    if (e.key === ' ' && e.target.tagName !== 'BUTTON') { e.preventDefault(); toggle(); }
    if (e.key === 'ArrowRight') { e.preventDefault(); jump(1); }
    if (e.key === 'ArrowLeft') { e.preventDefault(); jump(-1); }
  });
  icon(false);
  if (around) addEventListener('message', (e) => {
    if (e.source === around && e.data && typeof e.data.at === 'number') { stop(); show(e.data.at); }
  });
  // `#at=12.5`: from that moment.
  const from = /^#at=([\d.]+)$/.exec(location.hash);
  window.__ready.then(() => show(from ? Number(from[1]) || 0 : 0));
})();
