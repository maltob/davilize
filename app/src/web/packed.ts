// The largest files of the site (the DuckDB engines and the spatial extension, about 30 MB each) are
// stored only as `<name>.gz` and unpacked here. Some hosts refuse large files (Cloudflare Pages: over
// 25 MiB), and not every host compresses WebAssembly on the way.

/** The bytes of `<url>.gz`, unpacked. */
export async function fetchPacked(url: string): Promise<Uint8Array> {
  const response = await fetch(`${url}.gz`);
  if (!response.ok) throw new Error(`cannot load ${url}.gz (HTTP ${response.status})`);
  const bytes = new Uint8Array(await response.arrayBuffer());
  // A server may label a .gz file as a compressed transfer, and then the browser has unpacked it.
  if (bytes[0] !== 0x1f || bytes[1] !== 0x8b) return bytes;
  const stream = new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

/**
 * A temporary address for the unpacked WebAssembly file, for code that loads it by address. Revoke
 * it after use. An address that is already temporary (an offline report carries its engine) is
 * returned as it is.
 */
export async function unpackedUrl(url: string): Promise<string> {
  if (url.startsWith("blob:")) return url;
  return URL.createObjectURL(new Blob([(await fetchPacked(url)) as BlobPart], { type: "application/wasm" }));
}
