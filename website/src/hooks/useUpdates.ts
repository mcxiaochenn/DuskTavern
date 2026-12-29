import { useEffect, useState } from 'react';
import type { PagesUpdatesIndex, PlatformId } from '../types/updates';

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
