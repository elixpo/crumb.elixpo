import Link from 'next/link'
import { pageMetadata } from '@/lib/seo'
import { Callout, Step, Steps } from '../DocsKit'

export const metadata = pageMetadata({ title: 'Discord', description: 'Link your Discord account to use any Crumb bot with your own Crumb, or run a Crumb bot in your own server.', path: '/docs/discord', keywords: ['Crumb Discord bot', 'Discord AI assistant', 'link Discord'] })

export default function DiscordDocsPage() {
  return <article>
    <p className="docs-eyebrow">Accounts</p>
    <h1>Discord</h1>
    <p className="docs-lede">Link your Discord account to use Crumb through any server&apos;s Crumb bot. When you mention the bot, the turn runs on your own Crumb, with your own connectors and Pollinations balance, and you approve every reply before it is posted.</p>

    <h2 id="how-it-works">How it works</h2>
    <p>There is no shared, hosted Crumb bot. Each server owner runs their own bot with <code>crumb discord serve</code>. When you mention one of these bots, the Crumb relay looks up which Crumb account your Discord account is linked to and sends the message to your own Crumb. Your Crumb drafts the reply, you approve it, and the owner&apos;s bot posts it. The server owner&apos;s channel and posting rules still apply.</p>
    <p>If you haven&apos;t linked Discord, the bot asks you to link your account here first. Nobody else&apos;s Crumb or balance answers for you.</p>
    <Callout type="note" title="Keep Crumb running">
      <p>Your Crumb must be running (in the terminal, in VS Code, or as the background job) for your mentions to be answered. Otherwise the bot tells you your Crumb is offline.</p>
    </Callout>

    <h2 id="link">Link your Discord account</h2>
    <Steps>
      <Step title="Sign in"><p>Sign in to crumb.elixpo.com with your Elixpo account.</p></Step>
      <Step title="Open the Discord page"><p>Go to <Link href="/connect/discord">Connect → Discord</Link> and choose <strong>Link Discord</strong>.</p></Step>
      <Step title="Approve at Discord"><p>Discord asks you to let Crumb know who you are (the <code>identify</code> permission). Approve, and you come back to Crumb with your Discord username shown.</p></Step>
    </Steps>
    <p>A Discord account can be linked to one Crumb account at a time. To move it, unlink it from the other account first. Linking again from the same Crumb account replaces the old link.</p>

    <h2 id="own-bot">Run a Crumb bot in your own server</h2>
    <p>To have a Crumb bot in a server you manage, create your own Discord application, then run these in your terminal:</p>
    <Steps>
      <Step title="crumb discord setup"><p>Sets up the bot from your own Discord application and prints the link to invite it to your server.</p></Step>
      <Step title="crumb discord init"><p>Writes a starter <code>.crumb/discord.json</code>: the servers and channels the bot may act in, and how. It starts with drafts only and no auto-posting.</p></Step>
      <Step title="crumb discord serve"><p>Starts the bot on your machine.</p></Step>
    </Steps>
    <p>See the <Link href="/docs/reference/cli">CLI reference</Link> for the options.</p>

    <h2 id="what-is-stored">What is stored</h2>
    <ul>
      <li>Your Discord user ID and username, and the date you linked them.</li>
    </ul>
    <p>Crumb does not store your Discord messages or any Discord token. The token Discord gives Crumb during linking is used once to read your user ID and is then revoked. The relay passes messages between the bot and your Crumb without storing them.</p>
    <p>Unlink on the <Link href="/connect/discord">Discord page</Link> to delete the link. Deleting your Elixpo account deletes it too.</p>
  </article>
}
