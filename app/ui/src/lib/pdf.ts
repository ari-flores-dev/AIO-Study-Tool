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
