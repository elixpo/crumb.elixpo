import Link from 'next/link'
import { currentUser } from '@/lib/auth'
import { config } from '@/lib/cloudflare'
import { AccountMenu } from './AccountMenu'
import { GitHubIcon } from './GitHubIcon'
import { MobileNav } from './MobileNav'

export const NAV_LINKS = [
  { href: '/features', label: 'Features' },
  { href: '/skills', label: 'Skills' },
  { href: '/plugins', label: 'Plugins' },
  { href: '/docs', label: 'Docs' },
  { href: '/connect', label: 'Connect' },
] as const

const REPO = 'https://github.com/elixpo/crumb.elixpo'

export async function SiteHeader() {
  const user = await currentUser().catch(() => null)
  const accountsOrigin = (await config()).accountsOrigin
  return <header className="site-header">
    <div className="container header-inner">
      <Link className="brand" href="/" aria-label="Crumb home">
        <img className="brand-logo" src="/icon-192.png" alt="" width="28" height="28" />
        <span>Crumb</span>
      </Link>
      <nav className="primary-nav" aria-label="Main">
        {NAV_LINKS.map(link => <Link key={link.href} href={link.href}>{link.label}</Link>)}
      </nav>
      <div className="header-actions">
        <a className="icon-link" href={REPO} target="_blank" rel="noreferrer" aria-label="Crumb on GitHub"><GitHubIcon size={18} /></a>
        {user
          ? <AccountMenu name={user.displayName} email={user.email} avatarUrl={`${accountsOrigin}/api/avatar/${encodeURIComponent(user.id)}`} accountsOrigin={accountsOrigin} />
          : <Link className="button button-small" href="/login">Sign in</Link>}
        <MobileNav links={[...NAV_LINKS]} signedIn={Boolean(user)} />
      </div>
    </div>
  </header>
}
