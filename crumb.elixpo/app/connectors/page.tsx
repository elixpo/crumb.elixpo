import Link from 'next/link'
import { ChapterHero } from '@/app/components/ChapterHero'
import { CommandLine } from '@/app/components/CopyButton'
import { SiteFooter } from '@/app/components/SiteFooter'
import { SiteHeader } from '@/app/components/SiteHeader'
import { PlainWords } from '@/app/components/Story'
import { pageMetadata } from '@/lib/seo'
import { setupState } from '@/lib/setup-state'

const MANAGE_URL = 'https://enter.pollinations.ai/account#connectors'

export const metadata = pageMetadata({
  title: 'Connectors',
  description: 'Let Crumb\'s agent work in Gmail, Google Calendar, Slack, Notion, GitHub and other apps through Pollinations Connectors, with every action approved by you.',
  path: '/connectors',
  keywords: ['AI terminal connectors', 'Gmail AI agent', 'Slack AI agent', 'Notion AI agent', 'MCP connectors'],
})

/** Apps people ask for most. Pollinations offers many more; the full list is on its account page. */
const APPS = [
  { mark: 'GM', name: 'Gmail', copy: 'Find and summarize mail, and draft replies for you to check.' },
  { mark: 'CA', name: 'Google Calendar', copy: 'Look up your schedule and suggest or create events.' },
  { mark: 'SL', name: 'Slack', copy: 'Read channels you belong to and post messages you approve.' },
  { mark: 'NO', name: 'Notion', copy: 'Search pages and databases, and add notes to them.' },
  { mark: 'GH', name: 'GitHub', copy: 'Work with your issues and pull requests, and commit to a branch.' },
  { mark: 'GD', name: 'Google Drive', copy: 'Find files and read documents you point it to.' },
  { mark: 'GS', name: 'Google Sheets', copy: 'Read a sheet, or add and update rows.' },
]

const FACTS = [
  { title: 'Your accounts stay with Pollinations', copy: 'You sign in to each app on Pollinations, which uses Composio to reach it. Crumb never sees or stores those app passwords or tokens.' },
  { title: 'Every action asks first', copy: 'Crumb shows each connector action and waits for your yes, unless you grant that tool with /plugins allow or switch to full access. This needs Crumb 1.7.2 or later.' },
  { title: 'Off by default, easy to remove', copy: 'Nothing connects until you switch it on. /connectors off removes the agent\'s access in that project; disconnect an app at Pollinations to cut it off everywhere.' },
]

export default async function ConnectorsPage() {
  const { user, pollinations } = await setupState()

  return <><SiteHeader /><main className="story-page">
    <ChapterHero
      href="/connectors"
      art="plug"
      eyebrow="Connectors"
      title={<>Let the agent work in the apps you already use.</>}
      lead="Connectors give Crumb's agent tools for Gmail, Google Calendar, Slack, Notion, GitHub and more. You connect each app once at Pollinations, switch connectors on in Crumb, and approve every action."
    >
      <div className="button-row">
        <a className="button" href={MANAGE_URL} target="_blank" rel="noreferrer">Manage your apps at Pollinations ↗</a>
        <a className="button button-secondary" href="#setup">How to set it up</a>
      </div>
    </ChapterHero>

    <div className="container story-body">
      <PlainWords>
        <p>A connector is a door between the agent and one of your apps. Pollinations keeps the keys to those doors. Crumb only asks Pollinations to open one when you approve a step, such as &ldquo;summarize my unread mail&rdquo;.</p>
      </PlainWords>

      <section className="story-section">
        <h2 className="story-heading">Apps you can connect</h2>
        <p className="story-intro">The most requested ones. Pollinations lists many more; search for any app on its <a href={MANAGE_URL} target="_blank" rel="noreferrer">connectors page ↗</a>.</p>
        <div className="card-grid card-grid-2">
          {APPS.map(app => <article className="card" key={app.name}>
            <div className="package-head"><span className="mark-badge">{app.mark}</span><div><h3>{app.name}</h3></div></div>
            <p>{app.copy}</p>
          </article>)}
        </div>
      </section>

      <section className="story-section" id="setup">
        <h2 className="story-heading">Set it up in three steps</h2>
        <ol className="connect-steps">
          <li className={`connect-step ${pollinations ? 'done' : 'current'}`}>
            <span className="connect-step-marker">{pollinations ? '✓' : '1'}</span>
            <div className="connect-step-body">
              <h3>Connect Crumb to Pollinations</h3>
              {pollinations
                ? <p>Done: your Pollinations connection is active{user ? <> for <strong>{user.displayName}</strong></> : null}.</p>
                : <p>Connectors run on your Pollinations account. <Link href="/connect">Connect Pollinations</Link> and sign in from your terminal with <code>/auth login</code>.</p>}
            </div>
          </li>
          <li className={`connect-step ${pollinations ? 'current' : ''}`}>
            <span className="connect-step-marker">2</span>
            <div className="connect-step-body">
              <h3>Connect your apps at Pollinations</h3>
              <p>Open your <a href={MANAGE_URL} target="_blank" rel="noreferrer">Pollinations connectors ↗</a> and connect the apps you want. This is also where you check what is connected, and disconnect an app.</p>
            </div>
          </li>
          <li className="connect-step">
            <span className="connect-step-marker">3</span>
            <div className="connect-step-body">
              <h3>Switch connectors on in Crumb</h3>
              <p>Use Crumb 1.7.2 or later; check with <code>crumb --version</code>. In the project folder, run:</p>
              <CommandLine command="/connectors on" prompt="›" />
              <p className="muted">Then ask in plain words, such as &ldquo;what&apos;s on my calendar tomorrow?&rdquo;. If an app isn&apos;t connected yet, the agent gives you a sign-in link; it works for 10 minutes. Turn connectors off again with <code>/connectors off</code>.</p>
            </div>
          </li>
        </ol>
      </section>

      <section className="story-section">
        <h2 className="story-heading">What stays in your control</h2>
        <div className="card-grid card-grid-3 rule-cards">
          {FACTS.map((fact, index) => <article className="card" key={fact.title}><span className="step-number">{index + 1}</span><h3>{fact.title}</h3><p>{fact.copy}</p></article>)}
        </div>
      </section>

      <p className="page-foot">Connection status is shown at Pollinations for now; this page can&apos;t read it yet. Details on how the server is added are in the <Link href="/docs/mcp">MCP guide</Link>.</p>
    </div>
  </main><SiteFooter /></>
}
