import Link from 'next/link'
import { CommandLine } from '@/app/components/CopyButton'
import { SiteFooter } from '@/app/components/SiteFooter'
import { SiteHeader } from '@/app/components/SiteHeader'
import { SkillIcon } from '@/app/components/SkillIcon'
import { marketplacePackages } from '@/lib/marketplace'
import { pageMetadata } from '@/lib/seo'

const REPO = 'https://github.com/elixpo/crumb.elixpo'

export const metadata = pageMetadata({
  title: 'Skills',
  description: 'Install skills that teach Crumb\'s agent repeatable ways of working, such as code review and Rust maintenance.',
  path: '/skills',
  keywords: ['AI terminal skills', 'coding agent skills', 'terminal workflows', 'developer automation'],
})

const PLANNED = [
  { icon: 'database' as const, title: 'Database debugger', copy: 'Check schemas and migrations, spot likely mistakes, and keep every database change reviewable.' },
  { icon: 'repository' as const, title: 'Repository operator', copy: 'Help with branches, commits, releases and CI results, with every push left to you.' },
  { icon: 'incident' as const, title: 'Incident investigator', copy: 'Gather diagnostics, build a timeline and suggest safe recovery steps.' },
]

const STEPS = [
  { title: 'Browse', copy: 'See every package, what it does and what it needs.', command: '/marketplace' },
  { title: 'Install', copy: 'Files are checked against the catalog. Nothing turns on yet.', command: '/marketplace install crumb/code-review' },
  { title: 'Turn it on', copy: 'Enable the skill after reviewing it. Unload it any time.', command: '/skills load code-review' },
]

const skills = marketplacePackages.filter(entry => entry.skills?.length)

export default function SkillsPage() {
  return <><SiteHeader /><main className="page">
    <div className="container">
      <header className="page-head">
        <p className="eyebrow">Skills</p>
        <h1>Teach the agent how you like work done.</h1>
        <p className="lead">A skill is a set of instructions for a repeatable job: what to look at, which tools help, and when to stop and ask you. Skills install from the marketplace inside Crumb and stay off until you turn them on.</p>
        <div className="button-row">
          <Link className="button" href="/connect">Set up Crumb</Link>
          <a className="button button-secondary" href={`${REPO}/issues/new?template=skill.yml`} target="_blank" rel="noreferrer">Request a skill</a>
        </div>
      </header>

      <section className="section-tight">
        <h2 className="subhead">Add a skill in three commands</h2>
        <ol className="card-grid card-grid-3 numbered-cards">
          {STEPS.map((step, index) => <li className="card" key={step.title}>
            <span className="step-number">{index + 1}</span>
            <h3>{step.title}</h3>
            <p>{step.copy}</p>
            <CommandLine command={step.command} prompt="›" />
          </li>)}
        </ol>
      </section>

      <section className="section-tight">
        <h2 className="subhead">Available now</h2>
        <div className="card-grid card-grid-2">
          {skills.map(skill => <article className="card package-card" key={skill.id}>
            <div className="package-head"><SkillIcon kind="code" /><div><h3>{skill.display_name}</h3><code>{skill.id}</code></div><span className="version-chip">v{skill.version}</span></div>
            <p>{skill.description}</p>
            <CommandLine command={`/marketplace install ${skill.id}`} prompt="›" />
            {skill.skills?.[0] && <CommandLine command={`/skills load ${skill.skills[0].id}`} prompt="›" />}
          </article>)}
        </div>
      </section>

      <section className="section-tight">
        <h2 className="subhead">Planned</h2>
        <div className="card-grid card-grid-3">
          {PLANNED.map(skill => <article className="card" key={skill.title}>
            <div className="package-head"><SkillIcon kind={skill.icon} /><div><h3>{skill.title}</h3></div><span className="status-chip">Planned</span></div>
            <p>{skill.copy}</p>
          </article>)}
        </div>
      </section>

      <div className="cta-band">
        <div><h2>Missing a workflow?</h2><p>Tell us the job, a few example requests and the access it would need.</p></div>
        <div className="button-row"><a className="button button-inverse" href={`${REPO}/issues/new?template=skill.yml`} target="_blank" rel="noreferrer">Propose a skill</a></div>
      </div>
    </div>
  </main><SiteFooter /></>
}
