export const YAUWRITER_MCP_LIBRARY_VIEWS = ['library', 'open-book', 'new-book', 'skills', 'backup', 'nutstore', 'appearance', 'mcp', 'about', 'run', 'diagnostics'] as const

export const YAUWRITER_MCP_VIEWS = [
  'setup', 'architecture', 'characters', 'blueprint', 'manuscript', 'chapter',
  'plot', 'threads', 'knowledge', 'history', 'trash',
  'import', 'export', ...YAUWRITER_MCP_LIBRARY_VIEWS,
] as const

export type YauWriterMcpView = typeof YAUWRITER_MCP_VIEWS[number]
