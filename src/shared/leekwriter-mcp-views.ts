export const LEEKWRITER_MCP_LIBRARY_VIEWS = ['library', 'open-book', 'new-book', 'skills', 'backup', 'nutstore', 'appearance', 'mcp', 'about', 'run', 'diagnostics'] as const

export const LEEKWRITER_MCP_VIEWS = [
  'setup', 'architecture', 'characters', 'blueprint', 'manuscript', 'chapter',
  'plot', 'threads', 'knowledge', 'history', 'trash',
  'import', 'export', ...LEEKWRITER_MCP_LIBRARY_VIEWS,
] as const

export type LeekWriterMcpView = typeof LEEKWRITER_MCP_VIEWS[number]
