import Link from 'next/link'
import { headers } from 'next/headers'
import { FIRST_COMMANDS, platformFromUserAgent } from '@/lib/platform'
import { setupState } from '@/lib/setup-state'
import { CommandLine } from './components/CopyButton'
import { SetupCard } from './components/SetupCard'
import { SiteFooter } from './components/SiteFooter'
import { SiteHeader } from './components/SiteHeader'

const REPO = 'https://github.com/elixpo/crumb.elixpo'

const HIGHLIGHTS = [
  { title: 'Your shell stays yours', copy: 'Commands run in Bash, Zsh or PowerShell exactly as before. Crumb only steps in when you write in plain English.' },
  { title: 'It asks before acting', copy: 'Edits, commands and network access go through approvals you set. The model can never approve itself.' },
  { title: 'Sandboxed on Linux', copy: 'Agent commands run in a Landlock sandbox that can only write to your project, so ~/.ssh and your dotfiles stay untouched.' },
  { title: 'Works without AI', copy: 'If the network, a model or a plugin is down, Crumb is still a normal terminal. Nothing waits on a server to start.' },
]

const ROUTING = [
  { input: 'cargo test --workspace', handler: 'Your shell', network: 'No' },
  { input: 'why are the tests failing?', handler: 'Crumb agent', network: 'Yes' },
  { input: '/marketplace', handler: 'Crumb', network: 'Only to sync' },
  { input: 'summarize @README.md', handler: 'Agent, with that file', network: 'Yes' },
]

export default async function Home() {
  const [state, requestHeaders] = await Promise.all([setupState(), headers()])
  const platform = platformFromUserAgent(requestHeaders.get('user-agent'))

  return <><SiteHeader /><main>
    <section className="hero">
      <div className="container hero-grid">
        <div className="hero-copy">
          <p className="eyebrow">Open source · Written in Rust · MIT</p>
          <h1>Your terminal, with an agent that asks before it acts.</h1>
          <p className="lead">Type commands as you always do. Ask in plain English when you want help, and Crumb&apos;s agent reads your project, runs the steps and checks the result, with your approval for anything risky.</p>
          <div className="button-row">
            <Link className="button" href="/docs/getting-started">Get started</Link>
            <a className="button button-secondary" href={REPO} target="_blank" rel="noreferrer">View on GitHub</a>
          </div>
          <ul className="hero-proof">
            <li>Linux, macOS and Windows</li>
            <li>In Debian and Ubuntu</li>
            <li>Homebrew and Scoop</li>
          </ul>
        </div>
        <SetupCard state={state} platform={platform} />
      </div>
      <div className="container">
        <figure className="demo-frame">
          <video src="/media/crumb-demo.mp4" poster="/media/crumb-demo-poster.jpg" autoPlay muted loop playsInline preload="metadata" aria-label="A recorded Crumb session: git log runs as usual, then Crumb answers questions about the project from README.md and AGENTS.md" />
          <figcaption>A real session, recorded with Crumb 1.5: normal commands and plain-English questions in the same terminal.</figcaption>
        </figure>
      </div>
    </section>

    <section className="section">
      <div className="container">
        <div className="section-head">
          <p className="eyebrow">Why Crumb</p>
          <h2>An agent in your terminal, without giving up control.</h2>
        </div>
        <div className="card-grid card-grid-4">
          {HIGHLIGHTS.map(item => <article className="card" key={item.title}><h3>{item.title}</h3><p>{item.copy}</p></article>)}
        </div>
        <p className="section-link"><Link href="/features">See all features →</Link></p>
      </div>
    </section>

    <section className="section section-muted" id="first-commands">
      <div className="container split">
        <div className="section-head">
          <p className="eyebrow">First five minutes</p>
          <h2>Four things to type after installing.</h2>
          <p>Start Crumb in a project folder and try these in order. Lines that start with <code>/</code> are Crumb commands; everything else is either a shell command or a request for the agent.</p>
          <p className="section-link"><Link href="/docs/getting-started">Read the quickstart →</Link></p>
        </div>
        <ol className="command-steps">
          {FIRST_COMMANDS.map((item, index) => <li key={item.command}>
            <span className="step-number">{index + 1}</span>
            <div><CommandLine command={item.command} prompt={index === 0 ? '$' : '›'} /><p>{item.what}</p></div>
          </li>)}
        </ol>
      </div>
    </section>

    <section className="section">
      <div className="container split">
        <div className="section-head">
          <p className="eyebrow">Predictable by design</p>
          <h2>Commands stay commands. Questions go to the agent.</h2>
          <p>Crumb checks each line on your machine before anything else. Known commands go straight to your shell, so they never reach a model or the network.</p>
        </div>
        <div className="table-card" role="table" aria-label="What handles each kind of input">
          <div className="table-row table-head" role="row"><span role="columnheader">You type</span><span role="columnheader">Handled by</span><span role="columnheader">Network</span></div>
          {ROUTING.map(row => <div className="table-row" role="row" key={row.input}><code role="cell">{row.input}</code><span role="cell">{row.handler}</span><span role="cell">{row.network}</span></div>)}
        </div>
      </div>
    </section>

    <section className="section section-muted">
      <div className="container">
        <div className="section-head">
          <p className="eyebrow">Extend it</p>
          <h2>Skills for how to work. Plugins for what to work with.</h2>
        </div>
        <div className="card-grid card-grid-3">
          <Link className="card card-link" href="/skills"><h3>Skills</h3><p>Instructions for repeatable jobs, such as code review or Rust maintenance. Installed from the marketplace, off until you turn them on.</p><span>Browse skills →</span></Link>
          <Link className="card card-link" href="/plugins"><h3>Plugins</h3><p>Tools the agent can use through MCP servers, each with clear inputs, limited output and your approval.</p><span>Browse plugins →</span></Link>
          <Link className="card card-link" href="/connect"><h3>Pollinations</h3><p>The model provider behind the agent. Connect once in your browser; the key stays out of your terminal and config files.</p><span>Connect →</span></Link>
        </div>
      </div>
    </section>

    <section className="section">
      <div className="container">
        <div className="cta-band">
          <div>
            <h2>Try it in your next terminal session.</h2>
            <p>Install takes a minute, and your shell keeps working the whole time.</p>
          </div>
          <div className="button-row">
            <Link className="button button-inverse" href="/docs/getting-started">Get started</Link>
            <a className="button button-ghost" href={REPO} target="_blank" rel="noreferrer">Star on GitHub</a>
          </div>
        </div>
      </div>
    </section>
  </main><SiteFooter /></>
}
