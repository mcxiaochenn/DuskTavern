export type UpdateChannel = 'stable' | 'dev';

export type PlatformId = 'android' | 'windows' | 'linux';

export interface UpdateAssetPart {
  index: number;
  name: string;
  size: number;
  sha256: string;
  download_url: string;
}

export interface UpdateAsset {
  platform: string;
  arch: string;
  name: string;
  size: number;
  sha256: string;
  download_url: string;
  parts?: UpdateAssetPart[];
}

export interface ChannelManifest {
  schema: number;
  channel: UpdateChannel;
  version: string;
  build: number;
  git_sha?: string;
  tag: string;
  published_at: string;
  notes?: string;
  html_url?: string;
  assets: UpdateAsset[];
}

export interface PagesUpdatesIndex {
  schema: number;
  updated_at: string;
  channels: Partial<Record<UpdateChannel, ChannelManifest>>;
}
