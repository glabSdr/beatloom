import { useMemo, useState } from 'react'
import {
  ArrowRight,
  AudioWaveform,
  Check,
  Copy,
  Cpu,
  Download,
  FileAudio,
  FolderOpen,
  Gauge,
  Grid3x3,
  Laptop,
  ListMusic,
  Monitor,
  Piano,
  Sparkles,
  Terminal,
  type LucideIcon,
} from 'lucide-react'

import { GitHubIcon } from '@/components/github-icon'
import { ModeToggle } from '@/components/mode-toggle'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from '@/components/ui/card'
import { Separator } from '@/components/ui/separator'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { DOWNLOADS, LICENSE_NAME, LICENSE_URL, PARTNER_URL, REPO_URL, RELEASES_URL, detectOs, type Os } from '@/config'

function Logo() {
  return (
    <a href="#top" className="flex items-center gap-2 font-semibold tracking-tight">
      <img src="./favicon.svg" alt="" className="size-7" />
      Beatloom
    </a>
  )
}

function Header() {
  return (
    <header className="sticky top-0 z-40 border-b bg-background/80 backdrop-blur supports-[backdrop-filter]:bg-background/60">
      <div className="mx-auto flex h-14 max-w-6xl items-center gap-6 px-4 sm:px-6">
        <Logo />
        <nav className="hidden items-center gap-5 text-sm text-muted-foreground md:flex">
          <a href="#features" className="hover:text-foreground">Features</a>
          <a href="#open-source" className="hover:text-foreground">Open source</a>
          <a href="#download" className="hover:text-foreground">Download</a>
        </nav>
        <div className="ml-auto flex items-center gap-1">
          <Button variant="ghost" size="sm" asChild>
            <a href={REPO_URL} target="_blank" rel="noreferrer">
              <GitHubIcon className="size-4" />
              <span className="hidden sm:inline">GitHub</span>
            </a>
          </Button>
          <ModeToggle />
          <Button size="sm" asChild className="hidden sm:inline-flex">
            <a href="#download">
              <Download /> Download
            </a>
          </Button>
        </div>
      </div>
    </header>
  )
}

const SCREENS = [
  { id: 'playlist', label: 'Playlist', src: './screenshots/playlist.webp', alt: 'Beatloom playlist with pattern clips arranged into a song' },
  { id: 'rack', label: 'Channel rack', src: './screenshots/rack.webp', alt: 'Beatloom channel rack with a 16-step drum pattern' },
  { id: 'piano', label: 'Piano roll', src: './screenshots/piano.webp', alt: 'Beatloom piano roll editing a bass line' },
]

function Hero({ os }: { os: Os | null }) {
  const primary = os ? DOWNLOADS[os] : null
  return (
    <section id="top" className="relative overflow-hidden">
      <div
        aria-hidden
        className="pointer-events-none absolute inset-x-0 -top-40 -z-10 mx-auto h-[480px] max-w-4xl rounded-full bg-gradient-to-br from-primary/25 via-brand-2/10 to-transparent blur-3xl"
      />
      <div className="mx-auto max-w-6xl px-4 pt-16 pb-10 text-center sm:px-6 sm:pt-24">
        <Badge variant="outline" className="mb-6 gap-1.5 px-3 py-1 text-xs">
          <span className="size-1.5 rounded-full bg-emerald-500" /> Free &amp; open source · {LICENSE_NAME} licensed
        </Badge>
        <h1 className="mx-auto max-w-3xl text-4xl font-semibold tracking-tight text-balance sm:text-6xl">
          Make beats. Arrange songs. <span className="text-brand-text">Own every bit of it.</span>
        </h1>
        <p className="mx-auto mt-5 max-w-2xl text-base text-pretty text-muted-foreground sm:text-lg">
          Beatloom is a pattern-based music studio written in Rust. Program drums on a step sequencer, write melodies in a
          piano roll, arrange patterns into a song and export a WAV. It runs on Linux, Windows and macOS.
        </p>
        <div className="mt-8 flex flex-col items-center justify-center gap-3 sm:flex-row">
          <Button size="lg" asChild>
            <a href={primary ? primary.files[0].href : '#download'}>
              <Download /> {primary ? `Download for ${primary.label}` : 'Download'}
            </a>
          </Button>
          <Button size="lg" variant="outline" asChild>
            <a href={REPO_URL} target="_blank" rel="noreferrer">
              <GitHubIcon className="size-4" /> View source on GitHub
            </a>
          </Button>
        </div>
        <p className="mt-4 text-xs text-muted-foreground">
          No account · No subscription · No feature limits ·{' '}
          <a href="#download" className="underline underline-offset-4 hover:text-foreground">
            all platforms
          </a>
        </p>
      </div>

      <div className="mx-auto max-w-6xl px-4 pb-20 sm:px-6">
        <Tabs defaultValue="playlist" className="items-center">
          <TabsList>
            {SCREENS.map((s) => (
              <TabsTrigger key={s.id} value={s.id}>
                {s.label}
              </TabsTrigger>
            ))}
          </TabsList>
          {SCREENS.map((s) => (
            <TabsContent key={s.id} value={s.id} className="w-full">
              <div className="mt-2 overflow-hidden rounded-xl border bg-card shadow-2xl shadow-primary/10 ring-1 ring-black/5 dark:ring-white/5">
                <img src={s.src} alt={s.alt} width={1440} height={937} className="block h-auto w-full" loading="eager" />
              </div>
            </TabsContent>
          ))}
        </Tabs>
      </div>
    </section>
  )
}

const FEATURES: { icon: LucideIcon; title: string; text: string }[] = [
  { icon: Grid3x3, title: 'Channel rack & step sequencer', text: '8, 16 or 32 steps per bar, per-step velocity, plus volume, pan, mute and solo on every channel.' },
  { icon: Piano, title: 'Piano roll', text: 'Draw, move and resize notes from C0 to B8 with snap from 1/4 to 1/32, or hold Alt to place them freely.' },
  { icon: ListMusic, title: 'Playlist & song mode', text: 'Arrange pattern clips on a bar timeline. Repeat, clone and loop sections, then switch from pattern to song.' },
  { icon: FolderOpen, title: 'Browser & sampler', text: 'Audition WAV, MP3, OGG and FLAC in one click. Pitch by resampling, with ADSR, choke groups and polyphony limits.' },
  { icon: AudioWaveform, title: 'Built-in synths', text: 'Kick, snare, clap, hats, tom, bass, pluck and pad, all generated in code with no sample packs needed.' },
  { icon: Gauge, title: 'Transport', text: 'Tempo from 20 to 999 BPM, swing 0–100%, a metronome and a bar:beat:step position display.' },
  { icon: FileAudio, title: 'WAV export', text: 'Offline render to 44.1 kHz at 16 or 24 bit. The same project always renders the same file.' },
  { icon: Sparkles, title: 'AI arrangements (optional)', text: 'Describe a song and get patterns back. Works with Anthropic or any OpenAI-compatible API, using your own key.' },
  { icon: Cpu, title: 'Solid under the hood', text: 'Lock-free real-time audio engine and plain JSON project files. Missing samples or no sound card? It still opens, edits and exports.' },
]

function Features() {
  return (
    <section id="features" className="border-t bg-muted/30">
      <div className="mx-auto max-w-6xl px-4 py-20 sm:px-6">
        <div className="mx-auto max-w-2xl text-center">
          <h2 className="text-3xl font-semibold tracking-tight sm:text-4xl">Everything you need to finish a track</h2>
          <p className="mt-3 text-muted-foreground">Sketch a loop, turn it into a song and export it, all in one window.</p>
        </div>
        <div className="mt-12 grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
          {FEATURES.map(({ icon: Icon, title, text }) => (
            <Card key={title} className="gap-3">
              <CardHeader>
                <div className="mb-2 flex size-9 items-center justify-center rounded-lg bg-primary/15 text-brand-text">
                  <Icon className="size-5" />
                </div>
                <CardTitle className="text-base">{title}</CardTitle>
              </CardHeader>
              <CardContent className="text-sm text-muted-foreground">{text}</CardContent>
            </Card>
          ))}
        </div>
      </div>
    </section>
  )
}

const FREEDOMS = [
  'GPL-3.0: use it, study it, change it and share it. Improvements stay open for everyone.',
  'Free forever. No trial, no paid tier, no watermark, no feature limits.',
  'No account, no sign-in, no telemetry. Your music stays on your machine.',
  'The full source is on GitHub. Issues and pull requests are welcome.',
]

function OpenSource() {
  return (
    <section id="open-source" className="border-t">
      <div className="mx-auto grid max-w-6xl items-center gap-10 px-4 py-20 sm:px-6 lg:grid-cols-2">
        <div>
          <Badge variant="secondary" className="mb-4">Open source</Badge>
          <h2 className="text-3xl font-semibold tracking-tight sm:text-4xl">Completely open. Completely free.</h2>
          <p className="mt-3 text-muted-foreground">
            Every part of Beatloom is open source: the audio engine, the sequencer, the UI and the AI module. There is
            nothing to unlock and nothing to pay for.
          </p>
          <ul className="mt-6 space-y-3">
            {FREEDOMS.map((f) => (
              <li key={f} className="flex gap-3 text-sm">
                <Check className="mt-0.5 size-4 shrink-0 text-emerald-500" />
                <span>{f}</span>
              </li>
            ))}
          </ul>
          <div className="mt-8 flex flex-wrap gap-3">
            <Button asChild>
              <a href={REPO_URL} target="_blank" rel="noreferrer">
                <GitHubIcon className="size-4" /> github.com/glabSdr/beatloom
              </a>
            </Button>
            <Button variant="ghost" asChild>
              <a href={LICENSE_URL} target="_blank" rel="noreferrer">
                Read the license <ArrowRight />
              </a>
            </Button>
          </div>
        </div>
        <Card className="font-mono text-sm">
          <CardHeader>
            <CardTitle className="font-sans text-base">Build it yourself</CardTitle>
            <CardDescription className="font-sans">You need stable Rust. Everything else is in the repository.</CardDescription>
          </CardHeader>
          <CardContent>
            <CodeBlock
              lines={[
                'git clone https://github.com/glabSdr/beatloom',
                'cd beatloom',
                'cargo run --release -p beatloom',
                '# with the optional AI module:',
                'cargo run --release -p beatloom --features ai',
              ]}
            />
          </CardContent>
          <CardFooter className="font-sans text-xs text-muted-foreground">
            Linux needs the WebKitGTK and ALSA dev packages. See the README for each platform.
          </CardFooter>
        </Card>
      </div>
    </section>
  )
}

function CodeBlock({ lines }: { lines: string[] }) {
  const [copied, setCopied] = useState(false)
  const text = lines.filter((l) => !l.startsWith('#')).join('\n')
  return (
    <div className="relative rounded-lg border bg-muted/50 p-4 pr-12">
      <Button
        variant="ghost"
        size="icon"
        className="absolute top-2 right-2 size-7"
        aria-label="Copy commands"
        onClick={() => {
          navigator.clipboard?.writeText(text).then(() => {
            setCopied(true)
            setTimeout(() => setCopied(false), 1500)
          })
        }}
      >
        {copied ? <Check className="size-3.5" /> : <Copy className="size-3.5" />}
      </Button>
      <pre className="overflow-x-auto text-xs leading-6 sm:text-sm">
        {lines.map((l) => (
          <div key={l} className={l.startsWith('#') ? 'text-muted-foreground' : ''}>
            {l.startsWith('#') ? l : <><span className="text-muted-foreground select-none">$ </span>{l}</>}
          </div>
        ))}
      </pre>
    </div>
  )
}

const OS_ICON: Record<Os, LucideIcon> = { linux: Terminal, windows: Monitor, macos: Laptop }

function Downloads({ os }: { os: Os | null }) {
  const order: Os[] = ['linux', 'windows', 'macos']
  return (
    <section id="download" className="border-t bg-muted/30">
      <div className="mx-auto max-w-6xl px-4 py-20 sm:px-6">
        <div className="mx-auto max-w-2xl text-center">
          <h2 className="text-3xl font-semibold tracking-tight sm:text-4xl">Download Beatloom</h2>
          <p className="mt-3 text-muted-foreground">
            Prebuilt binaries for every desktop platform. Unpack and run. No installer and no admin rights needed.
          </p>
        </div>
        <div className="mt-12 grid gap-4 md:grid-cols-3">
          {order.map((key) => {
            const d = DOWNLOADS[key]
            const Icon = OS_ICON[key]
            const mine = os === key
            return (
              <Card key={key} className={mine ? 'ring-2 ring-primary' : ''}>
                <CardHeader>
                  <div className="flex items-center justify-between">
                    <div className="flex items-center gap-2">
                      <Icon className="size-5 text-brand-text" />
                      <CardTitle>{d.label}</CardTitle>
                    </div>
                    {mine && <Badge>Your system</Badge>}
                  </div>
                  <CardDescription>{d.note}</CardDescription>
                </CardHeader>
                <CardContent className="flex flex-col gap-2">
                  {d.files.map((f) => (
                    <Button key={f.file} variant={mine ? 'default' : 'outline'} className="justify-between" asChild>
                      <a href={f.href}>
                        <span className="flex items-center gap-2">
                          <Download /> {f.arch}
                        </span>
                      </a>
                    </Button>
                  ))}
                </CardContent>
              </Card>
            )
          })}
        </div>
        <p className="mt-8 text-center text-sm text-muted-foreground">
          Looking for an older version or checksums?{' '}
          <a href={RELEASES_URL} target="_blank" rel="noreferrer" className="font-medium text-foreground underline underline-offset-4">
            All releases on GitHub
          </a>
        </p>
      </div>
    </section>
  )
}

function Footer() {
  return (
    <footer className="border-t">
      <div className="mx-auto flex max-w-6xl flex-col gap-6 px-4 py-10 text-sm sm:px-6">
        <div className="flex flex-col items-start justify-between gap-4 sm:flex-row sm:items-center">
          <Logo />
          <nav className="flex flex-wrap gap-x-5 gap-y-2 text-muted-foreground">
            <a href="#features" className="hover:text-foreground">Features</a>
            <a href="#download" className="hover:text-foreground">Download</a>
            <a href={REPO_URL} target="_blank" rel="noreferrer" className="hover:text-foreground">Source</a>
            <a href={`${REPO_URL}/issues`} target="_blank" rel="noreferrer" className="hover:text-foreground">Issues</a>
            <a href={LICENSE_URL} target="_blank" rel="noreferrer" className="hover:text-foreground">{LICENSE_NAME} License</a>
          </nav>
        </div>
        <Separator />
        <div className="flex flex-col gap-2 text-xs text-muted-foreground sm:flex-row sm:items-center sm:justify-between">
          <p>© {new Date().getFullYear()} Beatloom contributors. Free and open source under the {LICENSE_NAME} license.</p>
          <p>
            In partnership with{' '}
            <a href={PARTNER_URL} target="_blank" rel="noopener" className="underline underline-offset-4 hover:text-foreground">
              punkolink.com
            </a>
          </p>
        </div>
        <p className="text-xs text-muted-foreground/80">
          Beatloom was generated entirely by AI as a just-for-fun project and has not been tested or debugged by humans.
          Use it at your own risk.
        </p>
      </div>
    </footer>
  )
}

export default function App() {
  const os = useMemo(detectOs, [])
  return (
    <div className="min-h-svh">
      <Header />
      <main>
        <Hero os={os} />
        <Features />
        <OpenSource />
        <Downloads os={os} />
      </main>
      <Footer />
    </div>
  )
}
