'use client'

import { useEffect, useState } from 'react'
import { copyText } from './CopyButton'
import { GitHubIcon } from './GitHubIcon'

const REPO = 'https://github.com/elixpo/crumb.elixpo'
const EMAIL = 'hello@elixpo.com'

function compact(value: number) {
  return new Intl.NumberFormat('en', { notation: 'compact', maximumFractionDigits: 1 }).format(value)
}

export function FooterActions() {
  const [copied, setCopied] = useState(false)
  const [stars, setStars] = useState<number | null>(null)
  useEffect(() => {
    fetch('/api/github/stars')
      .then(response => response.ok ? response.json() : null)
      .then(data => { if (typeof data?.stars === 'number') setStars(data.stars) })
      .catch(() => undefined)
  }, [])

  return <div className="footer-actions">
    <a className="pill" href={REPO} target="_blank" rel="noreferrer"><GitHubIcon />Star on GitHub{stars !== null && <b>{compact(stars)}</b>}</a>
    <button className="pill" type="button" onClick={async () => { await copyText(EMAIL); setCopied(true); window.setTimeout(() => setCopied(false), 1600) }}>
      {copied ? 'Email copied' : EMAIL}
    </button>
  </div>
}
