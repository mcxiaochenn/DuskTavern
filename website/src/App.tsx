import { useEffect, useMemo, useState } from 'react';
import {
  BookOpen,
  Check,
  Cloud,
  Copy,
  Cpu,
  Download,
  ExternalLink,
  Github,
  Layers,
  Monitor,
  Moon,
  ShieldCheck,
  Smartphone,
  Sparkles,
  Sun,
  Terminal,
} from 'lucide-react';
import { githubReleasesUrl, githubRepoUrl, siteConfig } from './config';
import {
  detectVisitorPlatform,
  downloadChunkedAsset,
  formatBytes,
  formatDate,
  hasChunkedParts,
  resolveDownloadHref,
  useUpdatesIndex,
} from './hooks/useUpdates';
import type { PlatformId, UpdateAsset, UpdateChannel } from './types/updates';

const PLATFORM_META: Record<
  PlatformId,
  { label: string; subtitle: string; extHint: string; icon: typeof Smartphone }
> = {
  android: {
    label: 'Android',
    subtitle: 'arm64-v8a 安装包',
    extHint: 'APK',
    icon: Smartphone,
  },
  windows: {
    label: 'Windows',
    subtitle: 'x64 绿色便携版',
    extHint: 'ZIP',
    icon: Monitor,
  },
  linux: {
    label: 'Linux',
    subtitle: 'x64 便携压缩包',
    extHint: 'tar.gz',
    icon: Terminal,
  },
};

const FEATURES = [
  {
    icon: ShieldCheck,
    title: '本地优先，数据自主',
    desc: '角色卡、对话历史与世界书以清晰的文件结构保存在本地，不绑定封闭云端账号。',
  },
  {
    icon: Cpu,
    title: '原生 Rust 核心引擎',
    desc: '世界书递归扫描、Prompt 组装与流式通信交由 Rust 原生驱动，流畅低开销。',
  },
  {
    icon: BookOpen,
    title: '社区格式无损兼容',
    desc: '支持 Character Card V2 / V3、CharX 容器与世界书导入导出，完整保留扩展字段。',
  },
  {
    icon: Cloud,
    title: '多端增量同步',
    desc: '支持 WebDAV 与 S3 兼容存储，冲突分支永不静默覆盖，Android 与桌面端无缝衔接。',
  },
  {
    icon: Layers,
    title: 'Dusklight Glass 视觉',
    desc: '暮光青绿配色与克制毛玻璃层次，内置三档画质护栏，兼顾质感与移动端高刷体验。',
  },
  {
    icon: Sparkles,
    title: 'MIT 净室开源',
    desc: '100% 独立原创实现与严格许可证门禁，代码公开透明，欢迎社区共同参与。',
  },
];

function useTheme() {
  const [dark, setDark] = useState<boolean>(() => {
    if (typeof window === 'undefined') return true;
    const saved = window.localStorage.getItem('dusk-website-theme');
    if (saved === 'light') return false;
    if (saved === 'dark') return true;
    return !window.matchMedia('(prefers-color-scheme: light)').matches;
  });

  useEffect(() => {
    const root = document.documentElement;
    if (dark) {
      root.classList.add('dark');
      window.localStorage.setItem('dusk-website-theme', 'dark');
    } else {
      root.classList.remove('dark');
      window.localStorage.setItem('dusk-website-theme', 'light');
    }
  }, [dark]);

  return { dark, toggle: () => setDark((prev) => !prev) };
}

function findPlatformAsset(assets: UpdateAsset[], platform: PlatformId): UpdateAsset | undefined {
  return assets.find((item) => item.platform.toLowerCase() === platform);
}

export default function App() {
  const { dark, toggle } = useTheme();
  const { data, loading, error } = useUpdatesIndex();
  const visitorPlatform = useMemo(() => detectVisitorPlatform(), []);
  const [channel, setChannel] = useState<UpdateChannel>('stable');
  const [copiedSha, setCopiedSha] = useState<string | null>(null);
  const [downloadingName, setDownloadingName] = useState<string | null>(null);
  const [downloadPercent, setDownloadPercent] = useState<number>(0);
  const [downloadError, setDownloadError] = useState<string | null>(null);

  async function handleChunkedDownload(asset: UpdateAsset) {
    if (downloadingName) return;
    setDownloadingName(asset.name);
    setDownloadPercent(0);
    setDownloadError(null);
    try {
      await downloadChunkedAsset(asset, (pct) => setDownloadPercent(pct));
    } catch (err) {
      setDownloadError(
        err instanceof Error ? err.message : '下载失败，请稍后重试或改用备用直链。',
      );
    } finally {
      setDownloadingName(null);
    }
  }

  // If stable is not yet published on the mirror but dev is available, default gracefully to dev.
  useEffect(() => {
    if (!data) return;
    if (!data.channels.stable && data.channels.dev) {
      setChannel('dev');
    }
  }, [data]);

  const activeManifest = data?.channels[channel] ?? null;
  const primaryAsset = activeManifest
    ? findPlatformAsset(activeManifest.assets, visitorPlatform) ?? activeManifest.assets[0]
    : undefined;

  async function copySha(sha: string) {
    if (!sha) return;
    try {
      await navigator.clipboard.writeText(sha);
      setCopiedSha(sha);
      window.setTimeout(() => {
        setCopiedSha((current) => (current === sha ? null : current));
      }, 2000);
    } catch {
      // Ignore clipboard permission errors in restricted contexts.
    }
  }

  return (
    <div className="dusk-backdrop min-h-screen flex flex-col">
      {/* Floating Frosted Glass Navbar */}
      <header className="sticky top-0 z-30 px-4 pt-4">
        <nav
          aria-label="主导航"
          className="dusk-glass mx-auto flex max-w-5xl items-center justify-between rounded-full px-4 py-2.5 sm:px-6"
        >
          <a href="#" className="flex items-center gap-2.5 no-underline">
            <img
              src={dark ? './logo-dark.svg' : './logo-light.svg'}
              alt="DuskTavern"
              className="h-7 w-7 rounded-lg"
            />
            <span className="text-base font-semibold tracking-tight text-[var(--dusk-text-primary)]">
              {siteConfig.appName}
            </span>
            <span className="hidden text-xs font-medium text-[var(--dusk-text-muted)] sm:inline">
              {siteConfig.appNameZh}
            </span>
          </a>

          <div className="flex items-center gap-1.5 sm:gap-3">
            <a
              href="#downloads"
              className="rounded-full px-3 py-1.5 text-sm font-medium text-[var(--dusk-text-secondary)] transition-colors hover:text-[var(--dusk-text-primary)]"
            >
              下载
            </a>
            <a
              href="#features"
              className="hidden rounded-full px-3 py-1.5 text-sm font-medium text-[var(--dusk-text-secondary)] transition-colors hover:text-[var(--dusk-text-primary)] sm:inline-block"
            >
              特性
            </a>
            <a
              href={githubRepoUrl()}
              target="_blank"
              rel="noreferrer"
              className="dusk-pill-secondary inline-flex items-center gap-1.5 px-3 py-1.5 text-sm font-medium"
            >
              <Github className="h-4 w-4" />
              <span className="hidden sm:inline">GitHub</span>
            </a>
            <button
              type="button"
              onClick={toggle}
              aria-label={dark ? '切换到浅色模式' : '切换到深色模式'}
              className="dusk-pill-secondary inline-flex h-9 w-9 cursor-pointer items-center justify-center"
            >
              {dark ? <Sun className="h-4 w-4" /> : <Moon className="h-4 w-4" />}
            </button>
          </div>
        </nav>
      </header>

      <main className="mx-auto w-full max-w-5xl flex-1 px-4 pb-20 pt-14 sm:pt-20">
        {/* Hero Section */}
        <section className="mx-auto max-w-2xl text-center">
          <div className="mb-6 inline-flex items-center gap-2 rounded-full border border-[var(--dusk-border-subtle)] bg-[var(--dusk-brand-tint)] px-3.5 py-1 text-xs font-medium text-[var(--dusk-brand-primary)]">
            <Sparkles className="h-3.5 w-3.5" />
            <span>
              {activeManifest
                ? `${channel === 'stable' ? '稳定版' : '预览版'} v${activeManifest.version} · #${activeManifest.build}`
                : '跨平台 · 本地优先 · MIT 开源'}
            </span>
          </div>

          <h1 className="text-4xl font-semibold tracking-tight text-[var(--dusk-text-primary)] sm:text-5xl">
            暮光酒馆 · DuskTavern
          </h1>
          <p className="mt-4 text-base leading-relaxed text-[var(--dusk-text-secondary)] sm:text-lg">
            静谧深邃的跨平台 AI 角色扮演客户端。原生 Rust 核心、本地优先与多端同步，在 Android、Windows 与 Linux 上享受通透克制的 Dusklight Glass 体验。
          </p>

          <div className="mt-8 flex flex-wrap items-center justify-center gap-3">
            {primaryAsset ? (
              hasChunkedParts(primaryAsset) ? (
                <button
                  type="button"
                  disabled={downloadingName !== null}
                  onClick={() => handleChunkedDownload(primaryAsset)}
                  className="dusk-pill-primary inline-flex cursor-pointer items-center gap-2 px-6 py-3 text-sm font-semibold shadow-sm disabled:opacity-60"
                >
                  <Download className="h-4 w-4" />
                  <span>
                    {downloadingName === primaryAsset.name
                      ? `正在下载并校验 ${downloadPercent}%…`
                      : `下载 ${PLATFORM_META[visitorPlatform]?.label ?? primaryAsset.platform} 版`}
                  </span>
                  <span className="opacity-80">({formatBytes(primaryAsset.size)})</span>
                </button>
              ) : (
                <a
                  href={resolveDownloadHref(primaryAsset.download_url)}
                  download={primaryAsset.name}
                  className="dusk-pill-primary inline-flex items-center gap-2 px-6 py-3 text-sm font-semibold shadow-sm"
                >
                  <Download className="h-4 w-4" />
                  <span>
                    下载 {PLATFORM_META[visitorPlatform]?.label ?? primaryAsset.platform} 版
                  </span>
                  <span className="opacity-80">({formatBytes(primaryAsset.size)})</span>
                </a>
              )
            ) : (
              <a
                href={githubReleasesUrl()}
                target="_blank"
                rel="noreferrer"
                className="dusk-pill-primary inline-flex items-center gap-2 px-6 py-3 text-sm font-semibold"
              >
                <Download className="h-4 w-4" />
                <span>前往 GitHub Releases 下载</span>
              </a>
            )}

            <a
              href="#downloads"
              className="dusk-pill-secondary inline-flex items-center gap-2 px-5 py-3 text-sm font-medium"
            >
              <span>全部平台与通道</span>
            </a>
          </div>

          {activeManifest && (
            <p className="mt-4 text-xs text-[var(--dusk-text-muted)]">
              最近更新：{formatDate(activeManifest.published_at)} · 双线路分发（国内节点直连 / GitHub 官方源）
            </p>
          )}
        </section>

        {/* Downloads Section */}
        <section id="downloads" className="mt-20 scroll-mt-24">
          <div className="flex flex-col items-start justify-between gap-4 sm:flex-row sm:items-end">
            <div>
              <h2 className="text-2xl font-semibold tracking-tight text-[var(--dusk-text-primary)]">
                获取 DuskTavern
              </h2>
              <p className="mt-1 text-sm text-[var(--dusk-text-secondary)]">
                所有安装包均由云端自动构建并附带完整性校验码，安装前可在应用内自动验证。
              </p>
            </div>

            {/* Segmented Pill Channel Switcher */}
            <div
              role="tablist"
              aria-label="版本通道切换"
              className="inline-flex rounded-full border border-[var(--dusk-border-subtle)] bg-[var(--dusk-surface-elevated1)] p-1"
            >
              {(['stable', 'dev'] as const).map((item) => {
                const selected = channel === item;
                return (
                  <button
                    key={item}
                    type="button"
                    role="tab"
                    aria-selected={selected}
                    onClick={() => setChannel(item)}
                    className={`cursor-pointer rounded-full px-4 py-1.5 text-sm font-medium transition-colors ${
                      selected
                        ? 'bg-[var(--dusk-brand-primary)] text-[var(--dusk-text-on-primary)]'
                        : 'text-[var(--dusk-text-secondary)] hover:text-[var(--dusk-text-primary)]'
                    }`}
                  >
                    {item === 'stable' ? '稳定版' : '预览版'}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="mt-6">
            {loading ? (
              <div className="grid gap-4 md:grid-cols-3">
                {[0, 1, 2].map((idx) => (
                  <div
                    key={idx}
                    className="dusk-card h-48 animate-pulse bg-[var(--dusk-surface-elevated1)] p-6"
                  />
                ))}
              </div>
            ) : error || !activeManifest ? (
              <div className="dusk-card flex flex-col items-start justify-between gap-4 p-6 sm:flex-row sm:items-center">
                <div>
                  <h3 className="text-base font-semibold text-[var(--dusk-text-primary)]">
                    {channel === 'stable' ? '稳定版' : '预览版'}暂未同步至当前节点
                  </h3>
                  <p className="mt-1 text-sm text-[var(--dusk-text-secondary)]">
                    {error ?? '可切换另一版本通道，或直接前往 GitHub Releases 获取历史版本。'}
                  </p>
                </div>
                <a
                  href={githubReleasesUrl()}
                  target="_blank"
                  rel="noreferrer"
                  className="dusk-pill-secondary inline-flex shrink-0 items-center gap-1.5 px-4 py-2 text-sm font-medium"
                >
                  <span>GitHub Releases</span>
                  <ExternalLink className="h-3.5 w-3.5" />
                </a>
              </div>
            ) : (
              <>
                <div className="grid gap-4 md:grid-cols-3">
                  {(['android', 'windows', 'linux'] as const).map((plat) => {
                    const meta = PLATFORM_META[plat];
                    const Icon = meta.icon;
                    const asset = findPlatformAsset(activeManifest.assets, plat);
                    const isRecommended = plat === visitorPlatform;

                    return (
                      <article
                        key={plat}
                        className={`dusk-card flex flex-col justify-between p-6 ${
                          isRecommended ? 'ring-1 ring-[var(--dusk-brand-primary)]/40' : ''
                        }`}
                      >
                        <div>
                          <div className="flex items-center justify-between">
                            <div className="flex items-center gap-2.5">
                              <span className="inline-flex h-10 w-10 items-center justify-center rounded-2xl bg-[var(--dusk-brand-tint)] text-[var(--dusk-brand-primary)]">
                                <Icon className="h-5 w-5" />
                              </span>
                              <div>
                                <h3 className="text-base font-semibold text-[var(--dusk-text-primary)]">
                                  {meta.label}
                                </h3>
                                <p className="text-xs text-[var(--dusk-text-muted)]">
                                  {meta.subtitle}
                                </p>
                              </div>
                            </div>
                            {isRecommended && (
                              <span className="rounded-full bg-[var(--dusk-brand-tint)] px-2.5 py-0.5 text-xs font-medium text-[var(--dusk-brand-primary)]">
                                当前设备
                              </span>
                            )}
                          </div>

                          {asset ? (
                            <div className="mt-5 space-y-2 text-xs text-[var(--dusk-text-secondary)]">
                              <div className="flex items-center justify-between">
                                <span>文件大小</span>
                                <span className="dusk-mono font-medium text-[var(--dusk-text-primary)]">
                                  {formatBytes(asset.size)}
                                </span>
                              </div>
                              <div className="flex items-center justify-between">
                                <span>版本构建</span>
                                <span className="dusk-mono font-medium text-[var(--dusk-text-primary)]">
                                  v{activeManifest.version}+{activeManifest.build}
                                </span>
                              </div>
                              {asset.sha256 && (
                                <button
                                  type="button"
                                  onClick={() => copySha(asset.sha256)}
                                  className="mt-2 flex w-full cursor-pointer items-center justify-between gap-2 rounded-xl border border-[var(--dusk-border-subtle)] bg-[var(--dusk-surface-base)] px-3 py-1.5 text-left transition-colors hover:border-[var(--dusk-border-strong)]"
                                  title="复制 SHA-256 校验码"
                                >
                                  <span className="dusk-mono truncate text-[11px] text-[var(--dusk-text-muted)]">
                                    SHA-256: {asset.sha256.slice(0, 14)}…
                                  </span>
                                  {copiedSha === asset.sha256 ? (
                                    <Check className="h-3.5 w-3.5 shrink-0 text-[var(--dusk-semantic-success)]" />
                                  ) : (
                                    <Copy className="h-3.5 w-3.5 shrink-0 text-[var(--dusk-text-muted)]" />
                                  )}
                                </button>
                              )}
                            </div>
                          ) : (
                            <p className="mt-5 text-xs text-[var(--dusk-text-muted)]">
                              该通道暂未包含此平台构建包。
                            </p>
                          )}
                        </div>

                        <div className="mt-6 space-y-2">
                          {asset ? (
                            hasChunkedParts(asset) ? (
                              <>
                                <button
                                  type="button"
                                  disabled={downloadingName !== null}
                                  onClick={() => handleChunkedDownload(asset)}
                                  className={`${
                                    isRecommended ? 'dusk-pill-primary' : 'dusk-pill-secondary'
                                  } inline-flex w-full cursor-pointer items-center justify-center gap-2 px-4 py-2.5 text-sm font-medium disabled:opacity-60`}
                                >
                                  <Download className="h-4 w-4" />
                                  <span>
                                    {downloadingName === asset.name
                                      ? `正在下载 ${downloadPercent}%…`
                                      : `下载 ${meta.extHint}`}
                                  </span>
                                </button>
                                {asset.download_url && (
                                  <a
                                    href={resolveDownloadHref(asset.download_url)}
                                    target="_blank"
                                    rel="noreferrer"
                                    className="inline-flex w-full items-center justify-center gap-1 text-xs text-[var(--dusk-text-muted)] transition-colors hover:text-[var(--dusk-text-primary)]"
                                  >
                                    <span>GitHub 原包直链</span>
                                    <ExternalLink className="h-3 w-3" />
                                  </a>
                                )}
                              </>
                            ) : (
                              <a
                                href={resolveDownloadHref(asset.download_url)}
                                download={asset.name}
                                className={`${
                                  isRecommended ? 'dusk-pill-primary' : 'dusk-pill-secondary'
                                } inline-flex w-full items-center justify-center gap-2 px-4 py-2.5 text-sm font-medium`}
                              >
                                <Download className="h-4 w-4" />
                                <span>下载 {meta.extHint}</span>
                              </a>
                            )
                          ) : (
                            <span className="inline-flex w-full items-center justify-center rounded-full border border-[var(--dusk-border-subtle)] px-4 py-2.5 text-sm text-[var(--dusk-text-muted)]">
                              敬请期待
                            </span>
                          )}
                        </div>
                      </article>
                    );
                  })}
                </div>

                {downloadError && (
                  <p className="mt-4 rounded-2xl border border-red-400/30 bg-red-500/10 px-4 py-3 text-xs text-red-400">
                    {downloadError}
                  </p>
                )}

                {/* Release metadata & notes footer */}
                <div className="dusk-card mt-4 flex flex-col gap-3 p-5 sm:flex-row sm:items-center sm:justify-between">
                  <div className="space-y-1">
                    <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--dusk-text-muted)]">
                      <span className="dusk-mono rounded-full bg-[var(--dusk-surface-elevated2)] px-2.5 py-0.5 text-[var(--dusk-text-secondary)]">
                        {activeManifest.tag}
                      </span>
                      {activeManifest.git_sha && (
                        <span className="dusk-mono">{activeManifest.git_sha}</span>
                      )}
                      <span>发布于 {formatDate(activeManifest.published_at)}</span>
                    </div>
                    {activeManifest.notes && (
                      <p className="line-clamp-2 text-sm text-[var(--dusk-text-secondary)]">
                        {activeManifest.notes}
                      </p>
                    )}
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    <a
                      href={`./files/${channel}/SHA256SUMS.txt`}
                      target="_blank"
                      rel="noreferrer"
                      className="dusk-pill-secondary inline-flex items-center gap-1.5 px-3.5 py-2 text-xs font-medium"
                    >
                      <span>校验清单</span>
                    </a>
                    <a
                      href={activeManifest.html_url || githubReleasesUrl()}
                      target="_blank"
                      rel="noreferrer"
                      className="dusk-pill-secondary inline-flex items-center gap-1.5 px-3.5 py-2 text-xs font-medium"
                    >
                      <span>更新说明</span>
                      <ExternalLink className="h-3.5 w-3.5" />
                    </a>
                  </div>
                </div>
              </>
            )}
          </div>
        </section>

        {/* Features Section */}
        <section id="features" className="mt-24 scroll-mt-24">
          <div className="max-w-xl">
            <h2 className="text-2xl font-semibold tracking-tight text-[var(--dusk-text-primary)]">
              为沉浸式阅读与自由创作而生
            </h2>
            <p className="mt-1.5 text-sm text-[var(--dusk-text-secondary)]">
              没有冗余装饰与复杂门槛，聚焦流畅、私密与跨端一致的日常体验。
            </p>
          </div>

          <div className="mt-6 grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
            {FEATURES.map((feature) => {
              const Icon = feature.icon;
              return (
                <div key={feature.title} className="dusk-card p-6">
                  <span className="inline-flex h-10 w-10 items-center justify-center rounded-2xl bg-[var(--dusk-brand-tint)] text-[var(--dusk-brand-primary)]">
                    <Icon className="h-5 w-5" />
                  </span>
                  <h3 className="mt-4 text-base font-semibold text-[var(--dusk-text-primary)]">
                    {feature.title}
                  </h3>
                  <p className="mt-1.5 text-sm leading-relaxed text-[var(--dusk-text-secondary)]">
                    {feature.desc}
                  </p>
                </div>
              );
            })}
          </div>
        </section>
      </main>

      {/* Footer */}
      <footer className="border-t border-[var(--dusk-border-subtle)] bg-[var(--dusk-surface-base)]/70">
        <div className="mx-auto flex max-w-5xl flex-col items-center justify-between gap-3 px-4 py-8 text-xs text-[var(--dusk-text-muted)] sm:flex-row">
          <div className="flex items-center gap-2">
            <span>
              © {new Date().getFullYear()} {siteConfig.appName} ({siteConfig.appNameZh})
            </span>
            <span>·</span>
            <span>MIT License</span>
          </div>
          <div className="flex items-center gap-4">
            <a
              href={githubRepoUrl()}
              target="_blank"
              rel="noreferrer"
              className="transition-colors hover:text-[var(--dusk-text-primary)]"
            >
              源码仓库
            </a>
            <a
              href={githubReleasesUrl()}
              target="_blank"
              rel="noreferrer"
              className="transition-colors hover:text-[var(--dusk-text-primary)]"
            >
              全部版本
            </a>
            <a
              href="./files/updates.json"
              target="_blank"
              rel="noreferrer"
              className="dusk-mono transition-colors hover:text-[var(--dusk-text-primary)]"
            >
              updates.json
            </a>
          </div>
        </div>
      </footer>
    </div>
  );
}
