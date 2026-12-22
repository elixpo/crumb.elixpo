import Link from 'next/link'
import { pageMetadata } from '@/lib/seo'
import { Callout, Step, Steps } from '../DocsKit'

export const metadata = pageMetadata({ title: 'Discord', description: 'Link your Discord account to Crumb and add the Crumb bot to a server.', path: '/docs/discord', keywords: ['Crumb Discord bot', 'Discord AI assistant', 'link Discord'] })

export default function DiscordDocsPage() {
  return <article>
    <p className="docs-eyebrow">Accounts</p>
    <h1>Discord</h1>
    <p className="docs-lede">Crumb has a Discord bot that anyone can add to a server. Linking your Discord account tells the bot which messages are yours.</p>

    <h2 id="link">Link your Discord account</h2>
    <Steps>
      <Step title="Sign in"><p>Sign in to crumb.elixpo.com with your Elixpo account.</p></Step>
      <Step title="Open the Discord page"><p>Go to <Link href="/connect/discord">Connect → Discord</Link> and choose <strong>Link Discord</strong>.</p></Step>
      <Step title="Approve at Discord"><p>Discord asks you to let Crumb know who you are (the <code>identify</code> permission). Approve, and you come back to Crumb with your Discord username shown.</p></Step>
    </Steps>
    <p>A Discord account can be linked to one Crumb account at a time. To move it, unlink it from the other account first. Linking again from the same Crumb account replaces the old link.</p>

    <h2 id="add-the-bot">Add the bot to a server</h2>
    <p>On the <Link href="/connect/discord">Discord page</Link>, choose <strong>Add to server</strong> and pick a server. You need the Manage Server permission there. Members who haven&apos;t linked a Crumb account can&apos;t use your Crumb.</p>

    <h2 id="what-is-stored">What is stored</h2>
    <ul>
      <li>Your Discord user ID and username, and the date you linked them.</li>
      <li>For each server the bot is in: the server ID and name, and the settings its admins choose.</li>
    </ul>
    <p>Crumb does not store your Discord messages or any Discord token. The token Discord gives Crumb during linking is used once to read your user ID and is then revoked.</p>
    <p>Unlink on the <Link href="/connect/discord">Discord page</Link> to delete the link. Deleting your Elixpo account deletes it too.</p>

    <h2 id="your-crumb">Turns run on your own Crumb</h2>
    <Callout type="note" title="Coming soon">
      <p>When you ask the bot something, the work runs on your own Crumb, with your permissions, connectors and approvals. To connect your machine, you will run <code>crumb discord link</code>. This command is not available yet.</p>
    </Callout>
  </article>
}
