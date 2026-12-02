import { useEffect, useState } from 'react'
import { getSampleSources } from '../lib/api'

/** Shown whenever any view is displaying sample data because the backend is unreachable. */
export default function SampleDataBanner() {
  const [sources, setSources] = useState<string[]>(getSampleSources)

  useEffect(() => {
    const onSample = (event: Event) => setSources((event as CustomEvent<string[]>).detail)
    window.addEventListener('vigil:sample-data', onSample)
    return () => window.removeEventListener('vigil:sample-data', onSample)
  }, [])

  if (!sources.length) return null
  return (
    <div
      role="status"
      data-testid="sample-data-banner"
      className="sticky top-0 z-50 w-full border-b border-amber-500/40 bg-amber-500/15 px-4 py-2 text-center text-xs text-amber-200"
    >
      Backend unreachable. Showing sample data, not live incidents. Run <code className="font-mono">cargo run -p vigil-cli -- daemon</code> to connect.
    </div>
  )
}
