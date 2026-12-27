import type { LanguageRegistration, ThemeRegistration } from 'shiki'

type Palette = Record<
  'bg' | 'text' | 'comment' | 'steel' | 'glacier' | 'frost' | 'azure' | 'melt' | 'dusk' | 'flare',
  string
>

const rule = (scope: string[], foreground: string, fontStyle?: string) => ({
  scope,
  settings: { foreground, ...(fontStyle && { fontStyle }) }
})

const theme = (name: string, type: 'light' | 'dark', c: Palette): ThemeRegistration => ({
  name,
  type,
  colors: { 'editor.background': c.bg, 'editor.foreground': c.text },
  settings: [
    { settings: { background: c.bg, foreground: c.text } },
    rule(['string.unquoted.argument', 'variable', 'meta.argument'], c.text),
    rule(['punctuation', 'meta.brace', 'keyword.operator'], c.steel),
    rule(['entity.name.type', 'support.type', 'support.class', 'entity.name.tag'], c.frost),
    rule(
      [
        'support.type.property-name',
        'support.type.property-name punctuation',
        'entity.other.attribute-name',
        'variable.other.property',
        'entity.name.function',
        'support.function'
      ],
      c.glacier
    ),
    rule(['entity.name.command', 'entity.name.function.call', 'markup.heading'], c.glacier, 'bold'),
    rule(['entity.name.subcommand'], c.azure),
    rule(['keyword', 'storage', 'keyword.operator.expression', 'keyword.operator.new'], c.dusk, 'bold'),
    rule(['string', 'string punctuation', 'markup.inserted'], c.melt),
    rule(
      ['constant', 'constant.other.option', 'constant.other.option punctuation', 'variable.language'],
      c.azure
    ),
    rule(['variable.other.normal.shell', 'variable.parameter', 'punctuation.definition.variable'], c.dusk),
    rule(['comment', 'punctuation.definition.comment'], c.comment, 'italic'),
    rule(['invalid', 'markup.deleted'], c.flare)
  ]
})

export const yetiLight = theme('yeti-light', 'light', {
  bg: '#ffffff',
  text: '#0d2230',
  comment: '#566b7a',
  steel: '#4c6475',
  glacier: '#005f99',
  frost: '#1f5673',
  azure: '#1257d6',
  melt: '#00696f',
  dusk: '#4a43c9',
  flare: '#b3264a'
})

export const yetiDark = theme('yeti-dark', 'dark', {
  bg: '#101010',
  text: '#e4f1fa',
  comment: '#7890a1',
  steel: '#86a2b5',
  glacier: '#91d5ff',
  frost: '#c5e8fb',
  azure: '#5cb0ff',
  melt: '#8fe6e4',
  dusk: '#a9b8ff',
  flare: '#ff9db0'
})

export const subcommands: LanguageRegistration = {
  name: 'yeti-subcommands',
  scopeName: 'yeti.subcommands.injection',
  injectTo: ['source.shell'],
  injectionSelector: 'L:source.shell -string.quoted -comment, L:string.interpolated.dollar -comment',
  patterns: [
    {
      match: '(?<=yeti |git |nix |nix flake |cargo |systemctl |pnpm )[a-z][a-z-]*(?=\\s|$)',
      name: 'entity.name.subcommand.shell'
    }
  ],
  repository: {}
}
