// PDF reading with pdf.js, in the webview. It needs no native library on any platform, and
// its character maps, fonts and image decoders ship with the app (copied to /pdfjs by
// scripts/copy-pdfjs-assets.mjs), so it works offline.
import * as pdfjs from "pdfjs-dist/legacy/build/pdf.mjs";
import workerUrl from "pdfjs-dist/legacy/build/pdf.worker.min.mjs?url";
import type { TextItem } from "./api";

pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;

const asset = (path: string) => new URL(`/pdfjs/${path}/`, window.location.href).href;

export type PdfDocument = pdfjs.PDFDocumentProxy;
export type PdfPage = pdfjs.PDFPageProxy;

/** Open a PDF. The bytes are copied, so the caller's buffer stays usable. */
export function openPdf(bytes: Uint8Array): Promise<PdfDocument> {
  return pdfjs.getDocument({
    data: bytes.slice(),
    cMapUrl: asset("cmaps"),
    cMapPacked: true,
    standardFontDataUrl: asset("standard_fonts"),
    wasmUrl: asset("wasm"),
    iccUrl: asset("iccs"),
    enableXfa: false,
  }).promise;
}

/** The page's text runs with their boxes, in PDF points with y growing downwards. */
export async function pageItems(page: PdfPage): Promise<TextItem[]> {
  const viewport = page.getViewport({ scale: 1 });
  const content = await page.getTextContent();
  const out: TextItem[] = [];
  for (const item of content.items) {
    if (!("str" in item) || !item.str.trim()) continue;
    const t = pdfjs.Util.transform(viewport.transform, item.transform) as number[];
    const h = Math.hypot(t[2] ?? 0, t[3] ?? 0) || item.height || 10;
    out.push({ text: item.str, x: t[4] ?? 0, y: (t[5] ?? 0) - h, w: item.width, h });
  }
  return out;
}

/** Draw a page into a new canvas, `width` pixels wide. */
export async function renderPage(page: PdfPage, width: number): Promise<HTMLCanvasElement> {
  const base = page.getViewport({ scale: 1 });
  const viewport = page.getViewport({ scale: width / base.width });
  const canvas = document.createElement("canvas");
  canvas.width = Math.floor(viewport.width);
  canvas.height = Math.floor(viewport.height);
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("couldn't draw the page");
  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, canvas.width, canvas.height);
  await page.render({ canvas, canvasContext: ctx, viewport }).promise;
  return canvas;
}

export function canvasJpeg(canvas: HTMLCanvasElement, quality = 0.88): Promise<Uint8Array> {
  return new Promise((resolve, reject) =>
    canvas.toBlob(
      (blob) => (blob ? blob.arrayBuffer().then((b) => resolve(new Uint8Array(b)), reject) : reject(new Error("couldn't save the page image"))),
      "image/jpeg",
      quality,
    ),
  );
}

type Matrix = [number, number, number, number, number, number];
const multiply = (m: Matrix, n: Matrix): Matrix => [
  m[0] * n[0] + m[2] * n[1],
  m[1] * n[0] + m[3] * n[1],
  m[0] * n[2] + m[2] * n[3],
  m[1] * n[2] + m[3] * n[3],
  m[0] * n[4] + m[2] * n[5] + m[4],
  m[1] * n[4] + m[3] * n[5] + m[5],
];

/**
 * Boxes of the pictures drawn on a page (photos, scans of diagrams, embedded charts), in
 * the same units as `pageItems` (PDF points, y downwards). Pictures are drawn into a unit
 * square under the current transform, so the box is where that square lands. Vector
 * drawings aren't pictures to pdf.js; those can be cut out by hand.
 */
export async function pageImageBoxes(page: PdfPage): Promise<TextItem[]> {
  const viewport = page.getViewport({ scale: 1 });
  const ops = await page.getOperatorList();
  const O = pdfjs.OPS;
  const paints = new Set<number>([
    O.paintImageXObject,
    O.paintInlineImageXObject,
    O.paintImageMaskXObject,
    O.paintImageXObjectRepeat,
  ]);
  let ctm: Matrix = viewport.transform as Matrix;
  const stack: Matrix[] = [];
  const out: TextItem[] = [];
  for (let i = 0; i < ops.fnArray.length; i++) {
    const fn = ops.fnArray[i] ?? -1;
    const args = ops.argsArray[i] as unknown[];
    if (fn === O.save) stack.push(ctm);
    else if (fn === O.restore) ctm = stack.pop() ?? ctm;
    else if (fn === O.transform) ctm = multiply(ctm, args as unknown as Matrix);
    else if (fn === O.paintFormXObjectBegin) {
      stack.push(ctm);
      const m = args?.[0];
      if (Array.isArray(m) && m.length === 6) ctm = multiply(ctm, m as Matrix);
    } else if (fn === O.paintFormXObjectEnd) ctm = stack.pop() ?? ctm;
    else if (paints.has(fn)) {
      const corners = [
        [0, 0],
        [1, 0],
        [0, 1],
        [1, 1],
      ].map(([x, y]) => [ctm[0] * x! + ctm[2] * y! + ctm[4], ctm[1] * x! + ctm[3] * y! + ctm[5]] as const);
      const xs = corners.map((c) => c[0]);
      const ys = corners.map((c) => c[1]);
      const x = Math.min(...xs);
      const y = Math.min(...ys);
      out.push({ text: "", x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y });
    }
    if (out.length > 200) break;
  }
  return out;
}

/** The page's size in the units of `pageItems` and `pageImageBoxes`. */
export function pageSize(page: PdfPage): { width: number; height: number } {
  const v = page.getViewport({ scale: 1 });
  return { width: v.width, height: v.height };
}

/** Part of a canvas (crop as fractions of its size) as JPEG bytes. */
export function cropCanvas(
  canvas: HTMLCanvasElement,
  crop: { x: number; y: number; w: number; h: number },
): Promise<Uint8Array> {
  const sx = Math.floor(crop.x * canvas.width);
  const sy = Math.floor(crop.y * canvas.height);
  const sw = Math.max(1, Math.floor(crop.w * canvas.width));
  const sh = Math.max(1, Math.floor(crop.h * canvas.height));
  const out = document.createElement("canvas");
  out.width = sw;
  out.height = sh;
  const ctx = out.getContext("2d");
  if (!ctx) throw new Error("couldn't cut the picture");
  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, sw, sh);
  ctx.drawImage(canvas, sx, sy, sw, sh, 0, 0, sw, sh);
  return canvasJpeg(out, 0.9);
}
