import { useLayoutEffect } from 'react'
import { create } from 'zustand'
import type { CreativeVariantKind, CreativeVariantSlot } from '../../shared/creative-variants'

type Target = {
  kind: CreativeVariantKind
  scopeKey: string
  enabled: CreativeVariantSlot[]
  run: (slot: CreativeVariantSlot) => Promise<void>
}

export const useQuickFinalize = create<{ target: Target | null }>(() => ({ target: null }))

// Bind only the mounted editor. Drop its actions before another chapter paints.
export function useFinalizeTarget(target: Target) {
  useLayoutEffect(() => {
    useQuickFinalize.setState({ target })
    return () => {
      if (useQuickFinalize.getState().target === target) useQuickFinalize.setState({ target: null })
    }
  }, [target])
}
