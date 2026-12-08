// Draws the marks of the annotation editor (#1857) onto a canvas, the same way for the live view
// and the saved picture, so what the person sees is what is attached.

import {
  arrowHead,
  concealBlock,
  counterRadius,
  fontSize,
  outputRect,
  PAINT,
  strokeWidth,
  type Marks,
  type Rect,
  type Shape,
} from "./model";

/** White edge around marks and text, so they stay visible on any background. */
const HALO = "#ffffff";
const FONT = "600 {size}px system-ui, -apple-system, 'Segoe UI', sans-serif";

function font(size: number): string {
  return FONT.replace("{size}", String(size));
}

/** Pixelates `rect` of the canvas in place: each block takes one colour of the area below. */
function conceal(ctx: CanvasRenderingContext2D, rect: Rect, block: number) {
  const width = Math.round(rect.width);
  const height = Math.round(rect.height);
  if (width < 1 || height < 1) return;
  const x = Math.round(rect.x);
  const y = Math.round(rect.y);
  const cols = Math.max(1, Math.ceil(width / block));
  const rows = Math.max(1, Math.ceil(height / block));
  const data = ctx.getImageData(x, y, width, height).data;
  for (let row = 0; row < rows; row += 1) {
    for (let col = 0; col < cols; col += 1) {
      const x0 = col * block;
      const y0 = row * block;
      const x1 = Math.min(width, x0 + block);
      const y1 = Math.min(height, y0 + block);
      let r = 0;
      let g = 0;
      let b = 0;
      let n = 0;
      // Every third pixel in each direction is plenty for an average.
      for (let py = y0; py < y1; py += 3) {
        for (let px = x0; px < x1; px += 3) {
          const i = (py * width + px) * 4;
          r += data[i] ?? 0;
          g += data[i + 1] ?? 0;
          b += data[i + 2] ?? 0;
          n += 1;
        }
      }
      ctx.fillStyle = `rgb(${String(Math.round(r / n))} ${String(Math.round(g / n))} ${String(Math.round(b / n))})`;
      ctx.fillRect(x + x0, y + y0, x1 - x0, y1 - y0);
    }
  }
}

function line(ctx: CanvasRenderingContext2D, points: readonly (readonly [number, number])[]) {
  ctx.beginPath();
  points.forEach(([x, y], i) => {
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  });
  ctx.stroke();
}

function drawShape(ctx: CanvasRenderingContext2D, shape: Shape, w: number, h: number) {
  const stroke = strokeWidth(w, h);
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  switch (shape.kind) {
    case "conceal":
      conceal(ctx, shape.rect, concealBlock(w, h));
      return;
    case "marker":
      ctx.save();
      ctx.globalAlpha = 0.35;
      ctx.fillStyle = PAINT[shape.color];
      ctx.fillRect(shape.rect.x, shape.rect.y, shape.rect.width, shape.rect.height);
      ctx.restore();
      return;
    case "rect": {
      const { x, y, width, height } = shape.rect;
      ctx.strokeStyle = HALO;
      ctx.lineWidth = stroke + 2;
      ctx.strokeRect(x, y, width, height);
      ctx.strokeStyle = PAINT[shape.color];
      ctx.lineWidth = stroke;
      ctx.strokeRect(x, y, width, height);
      return;
    }
    case "arrow": {
      const [left, right] = arrowHead(shape.from, shape.to, stroke);
      const shaft: [number, number][] = [
        [shape.from.x, shape.from.y],
        [shape.to.x, shape.to.y],
      ];
      const head: [number, number][] = [
        [left.x, left.y],
        [shape.to.x, shape.to.y],
        [right.x, right.y],
      ];
      for (const [color, width] of [
        [HALO, stroke + 2],
        [PAINT[shape.color], stroke],
      ] as const) {
        ctx.strokeStyle = color;
        ctx.lineWidth = width;
        line(ctx, shaft);
        line(ctx, head);
      }
      return;
    }
    case "text": {
      const size = fontSize(w, h);
      ctx.font = font(size);
      ctx.textBaseline = "top";
      ctx.lineWidth = Math.max(3, Math.round(size / 5));
      ctx.strokeStyle = HALO;
      shape.text.split("\n").forEach((text, i) => {
        const y = shape.at.y + i * size * 1.25;
        ctx.strokeText(text, shape.at.x, y);
        ctx.fillStyle = PAINT[shape.color];
        ctx.fillText(text, shape.at.x, y);
      });
      return;
    }
    case "counter": {
      const radius = counterRadius(w, h);
      ctx.beginPath();
      ctx.arc(shape.at.x, shape.at.y, radius, 0, Math.PI * 2);
      ctx.fillStyle = PAINT[shape.color];
      ctx.fill();
      ctx.lineWidth = Math.max(2, Math.round(radius / 6));
      ctx.strokeStyle = HALO;
      ctx.stroke();
      ctx.fillStyle = HALO;
      ctx.font = font(Math.round(radius * 1.1));
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(String(shape.n), shape.at.x, shape.at.y + radius * 0.05);
      ctx.textAlign = "start";
      return;
    }
  }
}

/** The picture with every mark, at full size (the crop is shown, not applied). */
export function drawMarks(
  ctx: CanvasRenderingContext2D,
  image: CanvasImageSource,
  marks: Marks,
  w: number,
  h: number,
  draft: Shape | null = null,
) {
  ctx.clearRect(0, 0, w, h);
  ctx.drawImage(image, 0, 0, w, h);
  for (const shape of marks.shapes) drawShape(ctx, shape, w, h);
  if (draft !== null) drawShape(ctx, draft, w, h);
}

/** Dims what a crop leaves out and frames what stays. */
export function drawCrop(ctx: CanvasRenderingContext2D, crop: Rect, w: number, h: number) {
  ctx.save();
  ctx.fillStyle = "rgb(0 0 0 / 0.5)";
  ctx.beginPath();
  ctx.rect(0, 0, w, h);
  ctx.rect(crop.x, crop.y, crop.width, crop.height);
  ctx.fill("evenodd");
  ctx.setLineDash([strokeWidth(w, h) * 3, strokeWidth(w, h) * 2]);
  ctx.lineWidth = Math.max(1, strokeWidth(w, h) / 2);
  ctx.strokeStyle = HALO;
  ctx.strokeRect(crop.x, crop.y, crop.width, crop.height);
  ctx.restore();
}

/** The finished picture as a PNG (Base64 without prefix), cropped. */
export async function exportPng(
  image: CanvasImageSource,
  marks: Marks,
  w: number,
  h: number,
): Promise<{ readonly data: string; readonly size: number }> {
  const full = document.createElement("canvas");
  full.width = w;
  full.height = h;
  const ctx = full.getContext("2d", { willReadFrequently: true });
  if (ctx === null) throw new Error("no canvas");
  drawMarks(ctx, image, marks, w, h);
  const out = outputRect(marks, w, h);
  const cut = document.createElement("canvas");
  cut.width = Math.max(1, Math.round(out.width));
  cut.height = Math.max(1, Math.round(out.height));
  cut
    .getContext("2d")
    ?.drawImage(full, out.x, out.y, out.width, out.height, 0, 0, cut.width, cut.height);
  const blob = await new Promise<Blob | null>((resolve) => {
    cut.toBlob(resolve, "image/png");
  });
  if (blob === null) throw new Error("no png");
  const url = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      resolve(typeof reader.result === "string" ? reader.result : "");
    };
    reader.onerror = () => {
      reject(new Error("read failed"));
    };
    reader.readAsDataURL(blob);
  });
  return { data: url.slice(url.indexOf(",") + 1), size: blob.size };
}
