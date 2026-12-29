const DEFAULT_REPO = 'mcxiaochenn/DuskTavern';

export const siteConfig = {
  appName: 'DuskTavern',
  appNameZh: '暮光酒馆',
  githubRepo: (import.meta.env.VITE_GITHUB_REPO as string | undefined)?.trim() || DEFAULT_REPO,
  siteUrl: (import.meta.env.VITE_SITE_URL as string | undefined)?.trim() || '',
};

export function githubRepoUrl(): string {
  return `https://github.com/${siteConfig.githubRepo}`;
}

export function githubReleasesUrl(): string {
  return `${githubRepoUrl()}/releases`;
}
