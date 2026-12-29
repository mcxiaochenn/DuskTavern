import { useEffect, useState } from 'react';
import type { PagesUpdatesIndex, PlatformId, UpdateAsset } from '../types/updates';

export function detectVisitorPlatform(): PlatformId {
  if (typeof navigator === 'undefined') return 'android';
  const ua = `${navigator.userAgent} ${navigator.platform || ''}`.toLowerCase();
  if (ua.includes('android')) return 'android';
  if (ua.includes('win')) return 'windows';
  if (ua.includes('linux')) return 'linux';
  return 'android';
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '—';
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}

export function formatDate(iso: string): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return new Intl.DateTimeFormat('zh-CN', {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  }).format(d);
}

export function resolveDownloadHref(rawUrl: string): string {
  const trimmed = rawUrl.trim();
  if (!trimmed) return '#';
  if (trimmed.startsWith('https://') || trimmed.startsWith('http://')) {
    return trimmed;
  }
  return `./${trimmed.replace(/^\.?\//, '')}`;
}

export function hasChunkedParts(asset: UpdateAsset | undefined): boolean {
  return Boolean(asset && Array.isArray(asset.parts) && asset.parts.length > 0);
}

async function computeSha256Hex(chunks: Uint8Array[]): Promise<string | null> {
  if (typeof crypto === 'undefined' || !crypto.subtle) return null;
  let total = 0;
  for (const c of chunks) total += c.byteLength;
  const merged = new Uint8Array(total);
  let offset = 0;
  for (const c of chunks) {
    merged.set(c, offset);
    offset += c.byteLength;
  }
  const digest = await crypto.subtle.digest('SHA-256', merged.buffer);
  return Array.from(new Uint8Array(digest))
    .map((b) => b.toString(16).padStart(2, '0'))
    .join('');
}

/**
 * Fetches ordered EdgeOne Pages chunks sequentially with real-time progress,
 * optionally verifies full-file SHA-256 in-browser, and saves as a single native file.
 */
export async function downloadChunkedAsset(
  asset: UpdateAsset,
  onProgress?: (percent: number) => void,
): Promise<void> {
  const parts = [...(asset.parts ?? [])].sort((a, b) => a.index - b.index);
  if (parts.length === 0) {
    throw new Error('缺少分片下载地址');
  }

  const totalBytes =
    asset.size > 0 ? asset.size : parts.reduce((acc, item) => acc + (item.size || 0), 0);
  const collected: Uint8Array[] = [];
  let received = 0;

  onProgress?.(0);

  for (const part of parts) {
    const resp = await fetch(resolveDownloadHref(part.download_url), { cache: 'default' });
    if (!resp.ok) {
      throw new Error(`分片下载失败（HTTP ${resp.status}）`);
    }
    const contentType = (resp.headers.get('content-type') || '').toLowerCase();
    if (contentType.includes('text/html')) {
      throw new Error('当前节点尚未同步该分片文件，请使用备用直链下载');
    }

    if (resp.body) {
      const reader = resp.body.getReader();
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        if (value) {
          collected.push(value);
          received += value.byteLength;
          if (totalBytes > 0) {
            onProgress?.(Math.min(99, Math.round((received / totalBytes) * 100)));
          }
        }
      }
    } else {
      const buf = new Uint8Array(await resp.arrayBuffer());
      collected.push(buf);
      received += buf.byteLength;
      if (totalBytes > 0) {
        onProgress?.(Math.min(99, Math.round((received / totalBytes) * 100)));
      }
    }
  }

  if (asset.sha256) {
    const actual = await computeSha256Hex(collected);
    if (actual && actual !== asset.sha256.toLowerCase()) {
      throw new Error('文件完整性校验未通过，请重试或改用备用直链下载');
    }
  }

  onProgress?.(100);

  const blobParts: BlobPart[] = collected.map(
    (chunk) => chunk.buffer.slice(chunk.byteOffset, chunk.byteOffset + chunk.byteLength) as ArrayBuffer,
  );
  const blob = new Blob(blobParts, { type: 'application/octet-stream' });
  const objectUrl = URL.createObjectURL(blob);
  try {
    const anchor = document.createElement('a');
    anchor.href = objectUrl;
    anchor.download = asset.name;
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
  } finally {
    window.setTimeout(() => URL.revokeObjectURL(objectUrl), 10_000);
  }
}

export function useUpdatesIndex() {
  const [data, setData] = useState<PagesUpdatesIndex | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let active = true;
    const controller = new AbortController();

    async function load() {
      try {
        setLoading(true);
        const resp = await fetch(`./files/updates.json?t=${Math.floor(Date.now() / 60000)}`, {
          signal: controller.signal,
          cache: 'no-cache',
        });
        if (!resp.ok) {
          throw new Error(`HTTP ${resp.status}`);
        }
        const contentType = (resp.headers.get('content-type') || '').toLowerCase();
        if (!contentType.includes('json')) {
          throw new Error('非 JSON 清单响应');
        }
        const parsed = (await resp.json()) as PagesUpdatesIndex;
        if (active) {
          setData(parsed);
          setError(null);
        }
      } catch (err) {
        if (active && !(err instanceof DOMException && err.name === 'AbortError')) {
          setError('暂无托管构建信息，请前往 GitHub Releases 查看。');
        }
      } finally {
        if (active) setLoading(false);
      }
    }

    load();
    return () => {
      active = false;
      controller.abort();
    };
  }, []);

  return { data, loading, error };
}
