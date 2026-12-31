import type * as maplibregl from 'maplibre-gl';

function seededRand(seed: number): () => number {
  let s = seed >>> 0;
  return () => {
    s = (s * 1664525 + 1013904223) >>> 0;
    return s / 4294967296;
  };
}

function makeCanvas(size = 128): [HTMLCanvasElement, CanvasRenderingContext2D] {
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d')!;
  return [canvas, ctx];
}

function addNoise(
  ctx: CanvasRenderingContext2D,
  size: number,
  seed: number,
  strength: number,
): void {
  const rand = seededRand(seed);
  const img = ctx.getImageData(0, 0, size, size);
  const d = img.data;
  for (let i = 0; i < d.length; i += 4) {
    const n = (rand() - 0.5) * strength;
    d[i] = Math.max(0, Math.min(255, d[i] + n));
    d[i + 1] = Math.max(0, Math.min(255, d[i + 1] + n));
    d[i + 2] = Math.max(0, Math.min(255, d[i + 2] + n));
  }
  ctx.putImageData(img, 0, 0);
}

function registerPattern(
  map: maplibregl.Map,
  id: string,
  canvas: HTMLCanvasElement,
  pixelRatio = 2,
): void {
  if (map.hasImage(id)) {
    return;
  }
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const data = ctx.getImageData(0, 0, canvas.width, canvas.height);
  map.addImage(
    id,
    { width: canvas.width, height: canvas.height, data: data.data },
    { pixelRatio },
  );
}

function makeGlassCurtainTexture(
  baseHex: string,
  spandrelRgba: string,
  glintRgba: string,
  mullionRgba: string,
  nightLit: boolean,
): HTMLCanvasElement {
  const size = 128;
  const [canvas, ctx] = makeCanvas(size);
  ctx.fillStyle = baseHex;
  ctx.fillRect(0, 0, size, size);

  const rand = seededRand(719);
  for (let y = 0; y < size; y += 16) {
    ctx.fillStyle = spandrelRgba;
    ctx.fillRect(0, y + 3, size, 9);
    ctx.fillStyle = glintRgba;
    ctx.fillRect(0, y + 3, size, 2);

    if (nightLit) {
      for (let x = 2; x < size; x += 16) {
        const r = rand();
        if (r > 0.62) {
          ctx.fillStyle = r > 0.84 ? 'rgba(255, 222, 152, 0.72)' : 'rgba(245, 202, 130, 0.48)';
          ctx.fillRect(x, y + 4, 12, 7);
        } else if (r > 0.5) {
          ctx.fillStyle = 'rgba(182, 218, 255, 0.34)';
          ctx.fillRect(x, y + 4, 12, 7);
        }
      }
    }
  }

  ctx.strokeStyle = mullionRgba;
  ctx.lineWidth = 1;
  for (let x = 0; x < size; x += 16) {
    ctx.beginPath();
    ctx.moveTo(x + 0.5, 0);
    ctx.lineTo(x + 0.5, size);
    ctx.stroke();
  }
  addNoise(ctx, size, 201, 4);
  return canvas;
}

function makeStandingSeamMetalTexture(
  baseHex: string,
  ribRgba: string,
  highlightRgba: string,
): HTMLCanvasElement {
  const size = 128;
  const [canvas, ctx] = makeCanvas(size);
  ctx.fillStyle = baseHex;
  ctx.fillRect(0, 0, size, size);

  for (let x = 0; x < size; x += 12) {
    ctx.fillStyle = ribRgba;
    ctx.fillRect(x, 0, 1, size);
    ctx.fillStyle = highlightRgba;
    ctx.fillRect(x + 1, 0, 1, size);
  }
  addNoise(ctx, size, 307, 5);
  return canvas;
}

export function installProceduralMapTextures(map: maplibregl.Map, isDark: boolean): void {
  if (isDark) {
    registerPattern(
      map,
      'tex-glass-curtain',
      makeGlassCurtainTexture(
        '#385270',
        'rgba(18, 30, 46, 0.46)',
        'rgba(195, 224, 255, 0.16)',
        'rgba(170, 204, 240, 0.18)',
        true,
      ),
    );
    registerPattern(
      map,
      'tex-roof-metal',
      makeStandingSeamMetalTexture(
        '#4c5f78',
        'rgba(18, 26, 38, 0.34)',
        'rgba(190, 212, 240, 0.12)',
      ),
    );
    return;
  }

  registerPattern(
    map,
    'tex-glass-curtain',
    makeGlassCurtainTexture(
      '#b4cbde',
      'rgba(66, 98, 126, 0.24)',
      'rgba(255, 255, 255, 0.36)',
      'rgba(240, 247, 252, 0.42)',
      false,
    ),
  );
  registerPattern(
    map,
    'tex-roof-metal',
    makeStandingSeamMetalTexture(
      '#9da8b5',
      'rgba(62, 74, 88, 0.22)',
      'rgba(255, 255, 255, 0.24)',
    ),
  );
}
