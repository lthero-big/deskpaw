/**
 * Lightweight 2D overlay canvas (`#fx-canvas`, z-index 55 right beneath `#pet-canvas`)
 * drawing authentic footprints (matching `crates/app/src/prints.rs`), dried fish & hearts
 * (`crates/effects/src/food.rs`), and yarn ball (`crates/effects/src/yarn.rs`).
 * Zero extra WebGL contexts; skips work completely when no FX are active.
 */

export type TrackStyle = 'snow' | 'wet' | 'mud';

export interface FootprintEvent {
  x: number;
  y: number;
  angle: number;
  shape: string;
  scale: number;
  source: 'stage' | 'cursor' | 'playground';
}

interface ActivePrint extends FootprintEvent {
  style: TrackStyle;
  age: number;
  life: number;
  strength: number;
  speck: boolean;
}

export interface PlaygroundFxState {
  visible: boolean;
  left: number;
  top: number;
  width: number;
  height: number;
  ball: {
    present: boolean;
    x: number;
    y: number;
    spin: number;
    grabbed: boolean;
  };
  food: {
    present: boolean;
    x?: number;
    y?: number;
    age?: number;
    eating_t?: number | null;
  };
}

const MAX_PRINTS = 160;

const TRACK_COLORS: Record<TrackStyle, { rim: string; fill: string; shine: string; life: number }> = {
  snow: {
    rim: 'rgba(77, 125, 170, 0.84)',
    fill: 'rgba(169, 209, 238, 0.94)',
    shine: 'rgba(249, 254, 255, 1)',
    life: 7.5,
  },
  wet: {
    rim: 'rgba(30, 60, 78, 0.54)',
    fill: 'rgba(79, 134, 158, 0.44)',
    shine: 'rgba(217, 250, 255, 0.82)',
    life: 4.5,
  },
  mud: {
    rim: 'rgba(73, 41, 26, 0.88)',
    fill: 'rgba(140, 87, 51, 0.95)',
    shine: 'rgba(196, 135, 81, 0.68)',
    life: 9.0,
  },
};

function shapeSizeFactor(shape: string): number {
  switch (shape) {
    case 'bear':
      return 1.27;
    case 'hamster':
      return 0.62;
    case 'bunny_front':
      return 0.78;
    case 'bunny_rear':
    case 'sole0':
    case 'sole1':
    case 'sole2':
      return 1.15;
    default:
      return 1.0;
  }
}

function traceFootprintPath(ctx: CanvasRenderingContext2D, shape: string, mudSpeck: boolean): void {
  const oval = (x: number, y: number, w: number, h: number) => {
    ctx.moveTo(x + w, y);
    ctx.ellipse(x, y, w, h, 0, 0, Math.PI * 2);
  };
  ctx.beginPath();
  if (shape === 'dot') {
    oval(0, 0, 4, 4);
  } else if (shape === 'web') {
    ctx.moveTo(-6, -5);
    ctx.lineTo(-2, -3);
    ctx.lineTo(0, -8);
    ctx.lineTo(2, -3);
    ctx.lineTo(6, -5);
    ctx.lineTo(2, 5);
    ctx.lineTo(-2, 5);
    ctx.closePath();
  } else if (shape.startsWith('sole')) {
    const kind = Number(shape.slice(4)) || 0;
    oval(0, -3, 5, 4);
    oval(0, 4, kind === 1 ? 4.7 : 3.8, 2.4);
    if (kind === 0) oval(0, 1, 3, 1.7);
    if (kind === 2) oval(0, -7, 3, 1);
  } else if (shape === 'bear') {
    oval(0, 2, 6, 4);
    for (let i = -2; i <= 2; i++) {
      oval(i * 2.9, -5 + Math.abs(i), 1.3, 1.6);
    }
  } else if (shape === 'bunny_front' || shape === 'bunny_rear') {
    const long = shape === 'bunny_rear';
    oval(0, 2, 3.4, long ? 6 : 3);
    for (let i = -1; i <= 1; i++) {
      oval(i * 2.6, long ? -5.6 : -3, 1.2, 1.8);
    }
  } else {
    const width = shape === 'fox' ? 0.77 : shape === 'dog' ? 1.08 : 1.0;
    const toe = shape === 'fox' ? 2.4 : shape === 'dog' ? 2.1 : 1.65;
    oval(0, 2, 3.6 * width, 2.9);
    for (const side of [-width, width]) {
      oval(side * 2, 3.5, 2, 1.8);
      oval(side * 1.95, -4.5, 1.55 * width, toe);
      oval(side * 5, -1.6, 1.5 * width, toe * 0.94);
      if (shape === 'dog' || shape === 'fox') {
        const r = shape === 'fox' ? 0.82 : 0.72;
        oval(side * 1.95, -4.5 - toe - 0.16, r, r);
        oval(side * 5, -1.6 - toe * 0.94 - 0.16, r, r);
      }
    }
  }
  if (mudSpeck) {
    oval(-7, 4, 1, 1);
    oval(5, 6, 0.74, 0.74);
  }
}

function drawHeart(ctx: CanvasRenderingContext2D, x: number, y: number, r: number, alpha: number): void {
  ctx.save();
  ctx.translate(x, y);
  ctx.globalAlpha = Math.max(0, Math.min(1, alpha));
  ctx.beginPath();
  ctx.moveTo(0, r * 0.78);
  ctx.bezierCurveTo(-r * 1.25, r * 0.12, -r * 1.15, -r * 0.95, 0, -r * 0.32);
  ctx.bezierCurveTo(r * 1.15, -r * 0.95, r * 1.25, r * 0.12, 0, r * 0.78);
  ctx.closePath();
  ctx.lineWidth = 3.2;
  ctx.strokeStyle = '#FFFFFF';
  ctx.stroke();
  ctx.fillStyle = '#EB4268';
  ctx.fill();
  ctx.restore();
}

function drawDriedFish(ctx: CanvasRenderingContext2D, x: number, y: number, age: number, eatingT: number | null): void {
  const t = eatingT ?? 0;
  const show =
    eatingT !== null
      ? Math.max(0, Math.min(1, 1 - t / 0.95))
      : Math.max(0, Math.min(1, Math.min(age / 0.24, (60 - age) * 4)));

  if (show > 0.01) {
    const bounce = Math.sin(show * Math.PI);
    const scale = (show + 0.14 * bounce) * 1.15;
    const liftY = 8 + 9 * bounce;
    ctx.save();
    ctx.translate(x, y - liftY);
    ctx.scale(scale, scale);

    // Subtle ground shadow
    ctx.fillStyle = 'rgba(0, 0, 0, 0.14)';
    ctx.beginPath();
    ctx.ellipse(0, liftY * 0.7, 15, 4.5, 0, 0, Math.PI * 2);
    ctx.fill();

    // Fish silhouette with crisp white sticker halo
    const traceFish = () => {
      ctx.beginPath();
      ctx.moveTo(14, 0);
      ctx.quadraticCurveTo(6, -9, -7, -5);
      ctx.lineTo(-16, -9.5);
      ctx.lineTo(-12.5, 0);
      ctx.lineTo(-16, 9.5);
      ctx.lineTo(-7, 5);
      ctx.quadraticCurveTo(6, 9, 14, 0);
      ctx.closePath();
    };
    traceFish();
    ctx.lineJoin = 'round';
    ctx.lineWidth = 5.5;
    ctx.strokeStyle = '#FFFFFF';
    ctx.stroke();
    ctx.fillStyle = '#DA9134';
    ctx.fill();

    // Stripe & eye details
    ctx.strokeStyle = '#9C5E18';
    ctx.lineWidth = 1.6;
    ctx.beginPath();
    ctx.moveTo(2, -4.5);
    ctx.quadraticCurveTo(0, 0, 2, 4.5);
    ctx.moveTo(-3, -4);
    ctx.quadraticCurveTo(-5, 0, -3, 4);
    ctx.stroke();

    ctx.fillStyle = '#2B190B';
    ctx.beginPath();
    ctx.arc(8.5, -1.2, 1.5, 0, Math.PI * 2);
    ctx.fill();

    ctx.restore();
  }

  if (eatingT !== null) {
    for (const [hx, start] of [
      [-14, 0.65],
      [12, 0.85],
    ] as const) {
      const u = (t - start) / (1.6 - start);
      if (u > 0 && u < 1) {
        const a = Math.min(u * 5, 1 - u * u);
        drawHeart(ctx, x + hx, y - 54 - 38 * u, 9, a);
      }
    }
  }
}

function drawYarnBall(ctx: CanvasRenderingContext2D, x: number, y: number, spin: number, grabbed: boolean): void {
  const r = 17;
  ctx.save();
  ctx.translate(x, y);

  // Ground shadow
  ctx.fillStyle = 'rgba(0, 0, 0, 0.16)';
  ctx.beginPath();
  ctx.ellipse(3, grabbed ? 22 : 16, 17, 5.5, 0, 0, Math.PI * 2);
  ctx.fill();

  const lift = grabbed ? -4 : 0;
  ctx.translate(0, lift);

  // Curled trailing yarn thread (matching crates/effects/src/yarn.rs)
  const traceTail = () => {
    ctx.beginPath();
    ctx.moveTo(6, 14);
    ctx.bezierCurveTo(16, 24, 20, 10, 28, 17);
  };
  ctx.lineCap = 'round';
  ctx.lineJoin = 'round';
  traceTail();
  ctx.strokeStyle = '#FFFFFF';
  ctx.lineWidth = 5;
  ctx.stroke();

  // White sticker halo
  ctx.fillStyle = '#FFFFFF';
  ctx.beginPath();
  ctx.arc(0, 0, r + 2.2, 0, Math.PI * 2);
  ctx.fill();

  // Colored yarn tail + main sphere
  traceTail();
  ctx.strokeStyle = '#E5B437';
  ctx.lineWidth = 2.2;
  ctx.stroke();

  ctx.fillStyle = '#E5B437';
  ctx.beginPath();
  ctx.arc(0, 0, r, 0, Math.PI * 2);
  ctx.fill();

  // Clipped rotating wound strands
  ctx.save();
  ctx.beginPath();
  ctx.arc(0, 0, r - 0.5, 0, Math.PI * 2);
  ctx.clip();
  ctx.strokeStyle = '#B98A1E';
  ctx.lineWidth = 1.3;
  const groups: ReadonlyArray<[number, number]> = [
    [0.5, 5],
    [-1.0, 4],
    [2.2, 4],
  ];
  for (const [turn, lines] of groups) {
    ctx.save();
    ctx.rotate(turn + spin);
    for (let i = 0; i < lines; i++) {
      const q = 3 + i * 3.2;
      ctx.beginPath();
      ctx.moveTo(-r, 5 - q);
      ctx.bezierCurveTo(-r / 3, -3 - q, r * 0.23, -3.7 - q, r * 0.7, 3 - q);
      ctx.stroke();
    }
    ctx.restore();
  }
  ctx.restore();

  ctx.restore();
}

export class FxOverlay {
  private readonly canvas: HTMLCanvasElement;
  private readonly ctx: CanvasRenderingContext2D;
  private prints: ActivePrint[] = [];
  private style: TrackStyle = 'snow';
  private count = 0;
  private dirty = false;
  private dpr = 1;
  private width = 1;
  private height = 1;

  constructor(canvas: HTMLCanvasElement) {
    this.canvas = canvas;
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      throw new Error('2D canvas unavailable');
    }
    this.ctx = ctx;
  }

  setTrackStyle(style: TrackStyle): void {
    this.style = style;
  }

  getTrackStyle(): TrackStyle {
    return this.style;
  }

  clearStagePrints(): void {
    this.prints = this.prints.filter((p) => p.source !== 'stage');
  }

  resize(cssW: number, cssH: number, dpr: number): void {
    this.dpr = Math.min(2.0, Math.max(1, dpr));
    this.width = Math.max(1, cssW);
    this.height = Math.max(1, cssH);
    const pw = Math.round(this.width * this.dpr);
    const ph = Math.round(this.height * this.dpr);
    if (this.canvas.width !== pw || this.canvas.height !== ph) {
      this.canvas.width = pw;
      this.canvas.height = ph;
    }
  }

  pushPrints(events: FootprintEvent[]): void {
    const spec = TRACK_COLORS[this.style];
    for (const ev of events) {
      // Avoid stacking prints directly on top of a recent mark
      const minDist = 11 * ev.scale * shapeSizeFactor(ev.shape);
      const minDist2 = minDist * minDist;
      let covered = false;
      for (let i = this.prints.length - 1; i >= 0; i--) {
        const prev = this.prints[i];
        if (prev.source === ev.source && prev.age < prev.life * 0.65) {
          const dx = prev.x - ev.x;
          const dy = prev.y - ev.y;
          if (dx * dx + dy * dy < minDist2) {
            covered = true;
            break;
          }
        }
      }
      if (covered) continue;
      this.count += 1;
      if (this.prints.length >= MAX_PRINTS) {
        this.prints.shift();
      }
      this.prints.push({
        ...ev,
        style: this.style,
        age: 0,
        life: spec.life,
        strength: this.style === 'mud' ? Math.max(0.48, 1 - (this.count % 40) * 0.012) : 1,
        speck: this.count % 3 === 1,
      });
    }
  }

  get activePrintCount(): number {
    return this.prints.length;
  }

  stepAndDraw(dt: number, pg: PlaygroundFxState | null): void {
    for (let i = this.prints.length - 1; i >= 0; i--) {
      this.prints[i].age += dt;
      if (this.prints[i].age >= this.prints[i].life) {
        this.prints.splice(i, 1);
      }
    }

    const hasPgFx = Boolean(pg && pg.visible && (pg.ball.present || pg.food.present));
    if (this.prints.length === 0 && !hasPgFx) {
      if (this.dirty) {
        this.ctx.setTransform(1, 0, 0, 1, 0, 0);
        this.ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
        this.dirty = false;
      }
      return;
    }

    this.dirty = true;
    const ctx = this.ctx;
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, this.width, this.height);

    // 1. Draw active footprints
    for (const p of this.prints) {
      const t = p.age / p.life;
      const opacity = Math.min(1, p.age / 0.1) * Math.min(1, (1 - t) * 2.2) * p.strength;
      if (opacity <= 0.02) continue;
      const colors = TRACK_COLORS[p.style];
      const dry = p.style === 'wet' ? Math.floor(8 * t) : 0;
      const baseScale = p.scale * shapeSizeFactor(p.shape) * (1 - dry * 0.045);

      ctx.save();
      ctx.translate(p.x, p.y);
      ctx.rotate(p.angle);
      ctx.globalAlpha = opacity;

      const drawLayer = (factor: number, dy: number, color: string) => {
        ctx.save();
        ctx.translate(0, dy * baseScale);
        ctx.scale(baseScale * factor, baseScale * factor);
        traceFootprintPath(ctx, p.shape, p.style === 'mud' && p.speck);
        ctx.fillStyle = color;
        ctx.fill();
        ctx.restore();
      };

      drawLayer(1.13, 0, colors.rim);
      drawLayer(1.0, 0.55, colors.shine);
      drawLayer(0.94, -0.28, colors.fill);
      if (p.style === 'wet') {
        drawLayer(0.79, 0, colors.rim);
      }
      ctx.restore();
    }

    // 2. Draw playground food & yarn ball clipped to the playground arena
    if (pg && pg.visible && (pg.food.present || pg.ball.present)) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(pg.left, pg.top, pg.width, pg.height);
      ctx.clip();
      if (pg.food.present && typeof pg.food.x === 'number' && typeof pg.food.y === 'number') {
        drawDriedFish(
          ctx,
          pg.left + pg.food.x,
          pg.top + pg.food.y,
          pg.food.age ?? 0,
          pg.food.eating_t ?? null,
        );
      }
      if (pg.ball.present) {
        drawYarnBall(ctx, pg.left + pg.ball.x, pg.top + pg.ball.y, pg.ball.spin, pg.ball.grabbed);
      }
      ctx.restore();
    }
  }
}
