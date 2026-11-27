export const REPO_URL = 'https://github.com/glabSdr/beatloom'
export const RELEASES_URL = `${REPO_URL}/releases`
export const LICENSE_URL = `${REPO_URL}/blob/main/LICENSE`
export const LICENSE_NAME = 'GPL-3.0'
export const PARTNER_URL = 'https://punkolink.com'

/** Release asset names. Upload files with exactly these names to each GitHub release (see site/README.md). */
const latest = (asset: string) => `${RELEASES_URL}/latest/download/${asset}`

export type Os = 'linux' | 'windows' | 'macos'

export const DOWNLOADS: Record<Os, { label: string; files: { arch: string; file: string; href: string }[]; note: string }> = {
  linux: {
    label: 'Linux',
    files: [{ arch: 'x86_64 · .tar.gz', file: 'beatloom-linux-x86_64.tar.gz', href: latest('beatloom-linux-x86_64.tar.gz') }],
    note: 'Needs WebKitGTK 4.1 and ALSA (installed on most desktops).',
  },
  windows: {
    label: 'Windows',
    files: [{ arch: 'x86_64 · .zip', file: 'beatloom-windows-x86_64.zip', href: latest('beatloom-windows-x86_64.zip') }],
    note: 'Windows 10/11. Uses the built-in WebView2 runtime.',
  },
  macos: {
    label: 'macOS',
    files: [
      { arch: 'Apple Silicon · .tar.gz', file: 'beatloom-macos-arm64.tar.gz', href: latest('beatloom-macos-arm64.tar.gz') },
      { arch: 'Intel · .tar.gz', file: 'beatloom-macos-x86_64.tar.gz', href: latest('beatloom-macos-x86_64.tar.gz') },
    ],
    note: 'Unsigned build: right-click → Open the first time.',
  },
}

export function detectOs(): Os | null {
  if (typeof navigator === 'undefined') return null
  const nav = navigator as Navigator & { userAgentData?: { platform?: string } }
  const p = (nav.userAgentData?.platform || nav.platform || nav.userAgent).toLowerCase()
  if (p.includes('win')) return 'windows'
  if (p.includes('mac') || p.includes('iphone') || p.includes('ipad')) return 'macos'
  if (p.includes('linux') || p.includes('x11')) return 'linux'
  return null
}
