import fs from 'node:fs'
import os from 'node:os'

// On macOS, os.tmpdir() points under /var/folders where /var is a symlink to /private/var.
// Canonicalizing TMPDIR keeps safeRoot() symlink checks deterministic in local test runs.
if (process.platform === 'darwin') {
  try {
    const canonical = fs.realpathSync(os.tmpdir())
    if (canonical && canonical !== process.env.TMPDIR) {
      process.env.TMPDIR = canonical
    }
  } catch {
    // ignore if tmpdir cannot be resolved
  }
}
