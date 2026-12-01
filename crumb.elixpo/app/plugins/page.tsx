import Link from 'next/link'
import { CommandLine } from '@/app/components/CopyButton'
import { SiteFooter } from '@/app/components/SiteFooter'
import { SiteHeader } from '@/app/components/SiteHeader'
import { marketplacePackages } from '@/lib/marketplace'
import { pageMetadata } from '@/lib/seo'

const REPO = 'https://github.com/elixpo/crumb.elixpo'

export const metadata = pageMetadata({
  title: 'Plugins',
  description: 'Give Crumb\'s agent tools through MCP servers, each with clear inputs, limited output and your approval.',
  path: '/plugins',
  keywords: ['AI terminal plugins', 'MCP terminal', 'developer tools', 'terminal integrations'],
})

const BUILT_IN = [
  { mark: 'FS', name: 'Workspace tools', copy: 'Read files, search folders and prepare edits inside the project you opened.', status: 'Built in' },
  { mark: 'GH', name: 'GitHub reading', copy: 'Read repositories, issues and pull requests over HTTPS, with no token required for public data.', status: 'Built in' },
  { mark: 'MCP', name: 'Your MCP servers', copy: 'Add any local MCP server. Crumb starts it with a cleared environment and passes only what you allow.', status: 'Built in' },
]

const mcps = marketplacePackages.filter(entry => entry.mcp_servers?.length)

export default function PluginsPage() {
  return <><SiteHeader /><main className="page">
    <div className="container">
      <header className="page-head">
        <p className="eyebrow">Plugins</p>
        <h1>Tools for the agent, on your terms.</h1>
        <p className="lead">Plugins let the agent do more than read and write files: query a service, check a pull request, call your own scripts. Each one runs through a typed interface with limited output, and anything that changes your work asks first.</p>
        <div className="button-row">
          <a className="button" href={`${REPO}/issues/new?template=plugin.yml`} target="_blank" rel="noreferrer">Request a plugin</a>
          <Link className="button button-secondary" href="/skills">Browse skills</Link>
        </div>
      </header>

      <section className="section-tight">
        <h2 className="subhead">Built in</h2>
        <div className="card-grid card-grid-3">
          {BUILT_IN.map(plugin => <article className="card" key={plugin.name}>
            <div className="package-head"><span className="mark-badge">{plugin.mark}</span><div><h3>{plugin.name}</h3></div><span className="status-chip ok">{plugin.status}</span></div>
            <p>{plugin.copy}</p>
          </article>)}
        </div>
      </section>

      {mcps.length > 0 && <section className="section-tight">
        <h2 className="subhead">From the marketplace</h2>
        <div className="card-grid card-grid-2">
          {mcps.map(plugin => <article className="card package-card" key={plugin.id}>
            <div className="package-head"><span className="mark-badge">MCP</span><div><h3>{plugin.display_name}</h3><code>{plugin.id}</code></div><span className="version-chip">v{plugin.version}</span></div>
            <p>{plugin.description}</p>
            <CommandLine command={`/marketplace install ${plugin.id}`} prompt="›" />
          </article>)}
        </div>
      </section>}

      <section className="section-tight split">
        <div>
          <h2 className="subhead">Skills, plugins and connectors</h2>
          <p className="muted">A skill explains how to approach a job. A plugin gives the agent a tool for it. A connector, such as Pollinations, lets Crumb use an outside service without its key reaching your terminal.</p>
        </div>
        <dl className="detail-list detail-list-cards">
          <div><dt>Skill</dt><dd>&ldquo;Review this Rust change carefully.&rdquo;</dd></div>
          <div><dt>Plugin</dt><dd>Read the diff and run the checks.</dd></div>
          <div><dt>Connector</dt><dd>Use your Pollinations account for the model.</dd></div>
        </dl>
      </section>

      <section className="section-tight">
        <h2 className="subhead">Safe by default</h2>
        <div className="card-grid card-grid-3">
          <article className="card"><h3>See the request</h3><p>Crumb shows what a tool wants to do before anything that changes your work.</p></article>
          <article className="card"><h3>Stop everything</h3><p>Ctrl+C stops the agent, the plugin and the command running underneath.</p></article>
          <article className="card"><h3>Remove it cleanly</h3><p>Uninstall a plugin or disconnect Pollinations; your shell keeps working.</p></article>
        </div>
      </section>
    </div>
  </main><SiteFooter /></>
}
