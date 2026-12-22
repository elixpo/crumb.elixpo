import Link from 'next/link'
import { ChapterHero } from '@/app/components/ChapterHero'
import { SiteFooter } from '@/app/components/SiteFooter'
import { SiteHeader } from '@/app/components/SiteHeader'
import { currentUser } from '@/lib/auth'
import { discordLink, installUrl } from '@/lib/discord'
import { pageMetadata } from '@/lib/seo'

export const metadata = pageMetadata({
  title: 'Discord',
  description: 'Link your Discord account to Crumb and add the Crumb bot to a server.',
  path: '/connect/discord',
  noIndex: true,
})

/** Results the Discord link, callback and unlink routes send back here. */
const NOTICES: Record<string, { tone: 'success' | 'error'; text: string }> = {
  linked: { tone: 'success', text: 'Your Discord account is linked.' },
  unlinked: { tone: 'success', text: 'Your Discord account is unlinked.' },
  taken: { tone: 'error', text: 'That Discord account is already linked to a different Crumb account. Unlink it there first, then try again.' },
  denied: { tone: 'error', text: 'The Discord request was cancelled, so nothing was linked. You can try again.' },
  invalid_state: { tone: 'error', text: 'That Discord sign-in link expired or was already used. Start again.' },
  invalid_session: { tone: 'error', text: 'Your sign-in changed while linking. Sign in again and retry.' },
  unavailable: { tone: 'error', text: 'Discord linking is not available yet. Please try again later.' },
  failed: { tone: 'error', text: 'Discord could not be linked. Please try again in a moment.' },
  unlink_failed: { tone: 'error', text: 'Discord could not be unlinked. Refresh the page and try again.' },
}

function date(seconds: number) {
  return new Date(seconds * 1000).toLocaleDateString('en-US', { dateStyle: 'medium' })
}

export default async function DiscordPage({ searchParams }: { searchParams: Promise<Record<string, string | string[] | undefined>> }) {
  const params = await searchParams
  const user = await currentUser()
  const [link, install] = await Promise.all([user ? discordLink(user.id) : null, installUrl()])
  const notice = NOTICES[typeof params.discord === 'string' ? params.discord : '']
  const reference = typeof params.error_ref === 'string' ? params.error_ref.replace(/[^a-z0-9-]/gi, '').slice(0, 16) : ''

  return <><SiteHeader /><main className="story-page">
    <ChapterHero href="/connect/discord" eyebrow="Account" title="Discord" art="people" lead="Link your Discord account so the Crumb bot knows which messages are yours, then add the bot to a server you manage." />
    <div className="container narrow story-body">
      {notice && <div className={`notice notice-${notice.tone}`} role="status">{notice.text}{reference && <> Reference: <code>{reference}</code></>}</div>}
      <section className="panel" id="discord">
        <div className="panel-head"><h2>Discord account</h2><Link href="/docs/discord">How it works →</Link></div>
        <ul className="session-list">
          <li className="session-row">
            {link
              ? <div>
                <strong>{link.discordUsername}<span className="status-chip ok">Linked</span></strong>
                <span>Linked {date(link.linkedAt)}</span>
              </div>
              : <div>
                <strong>Not linked</strong>
                <span>{user ? 'Crumb only asks Discord who you are. It never sees your messages or keeps a Discord token.' : 'Sign in to Crumb first, then link Discord.'}</span>
              </div>}
            {link
              ? <form method="post" action="/api/integrations/discord/unlink"><button className="button button-danger button-small" type="submit">Unlink</button></form>
              : <a className="button button-small" href={user ? '/api/integrations/discord/connect' : '/login?return_to=%2Fconnect%2Fdiscord'}>{user ? 'Link Discord' : 'Sign in to link'}</a>}
          </li>
          <li className="session-row">
            <div>
              <strong>Add Crumb to a server</strong>
              <span>{install ? 'You need the Manage Server permission on that server.' : 'The bot install link is not available yet.'}</span>
            </div>
            {install && <a className="button button-secondary button-small" href={install} target="_blank" rel="noreferrer">Add to server ↗</a>}
          </li>
        </ul>
      </section>
      <p className="page-foot">Replies from Crumb on Discord will run on your own Crumb, after you run <code>crumb discord link</code> in your terminal. That part is coming soon.</p>
    </div>
  </main><SiteFooter /></>
}
