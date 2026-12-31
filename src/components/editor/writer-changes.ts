import { ChangeSet, type ChangeSpec } from '@codemirror/state'
import { diff_match_patch, DIFF_EQUAL, DIFF_DELETE } from 'diff-match-patch'

// Keep unchanged ranges intact so CodeMirror can move selections and annotations.
export function writerChanges(before: string, after: string): ChangeSet {
  const changes: ChangeSpec[] = []
  let from = 0
  let to = 0
  let insert = ''
  function flush() {
    if (to !== from || insert) changes.push({ from, to, insert })
    insert = ''
    from = to
  }
  for (const [kind, text] of new diff_match_patch().diff_main(before, after)) {
    if (kind === DIFF_EQUAL) {
      flush()
      to += text.length
      from = to
    } else if (kind === DIFF_DELETE) {
      to += text.length
    } else {
      insert += text
    }
  }
  flush()
  return ChangeSet.of(changes, before.length)
}
