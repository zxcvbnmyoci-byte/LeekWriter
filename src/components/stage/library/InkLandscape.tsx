/** A small woodcut printed in the margin of the library and the chapter covers. */
export default function InkLandscape({ cover }: { cover?: string }) {
  if (cover === 'navy' || cover === 'umber') return (
    <svg className="ink-landscape" aria-hidden="true" viewBox="0 0 420 260" fill="currentColor">
      <path opacity=".25" d="M122 66 420 8v84L122 73Z" />
      <path d="M0 192 81 157 172 173 196 192 253 208H0ZM93 171l12-85h31l10 85ZM100 80h42v7h-42zm4-21h33v19h-7V65h-19v13h-7zm-7-4 22-18V25h3v12l23 18Z"/>
      <g stroke="currentColor" strokeWidth="3" fill="none">
        <path d="M15 218h240m-109 10h202m-277 8h109m104-26h124M214 115q12 1 18 10 4-12 19-16m17 35q9 0 14 7 2-8 13-11" />
      </g>
    </svg>
  )
  if (cover === 'sand' || cover === 'paper') return (
    <svg className="ink-landscape" aria-hidden="true" viewBox="0 0 420 260" fill="currentColor">
      <circle cx="134" cy="122" r="78" opacity=".3"/>
      <path d="M0 209 42 183 89 174 158 139 186 132 228 163 264 170 302 194 360 209Z" opacity=".55"/>
      <path d="M76 209 133 196 188 161 242 187 334 201 394 209Z"/>
      <path stroke="currentColor" strokeWidth="3" d="M30 219h339m-248 10h278m-328 10h104M120 121h216m-183-13h113" />
    </svg>
  )
  return (
    <svg className="ink-landscape" aria-hidden="true" viewBox="0 0 420 146" fill="currentColor">
      <circle cx="289" cy="48" r="31" fill="var(--accent)" opacity=".85" />
      <path opacity=".11" d="M0 106 45 89 63 90 112 65 132 70 185 44 194 49 212 46 250 65 283 61 340 26 354 33 369 29 420 60V118H0Z"/>
      <path opacity=".19" d="M15 115 98 91 122 88 149 75 164 79 194 65 247 83 263 90 299 76 323 81 374 52 391 58 420 48V108Z"/>
      <path opacity=".35" d="M0 124 64 118 106 104 131 96 145 99 168 91 211 111 248 115 205 117 187 122 96 121ZM252 108 300 98 326 85 341 86 381 69 420 78V108Z"/>
      <path opacity=".6" d="M274 121 326 110 360 100 372 95 386 96 420 77V121ZM90 130h113l-55 2Zm160 4 115-4-26 4Z"/>
      <g fill="none" stroke="currentColor" strokeLinecap="round">
        <path strokeWidth="1.5" d="M115 40q9 0 13 6 2-7 10-10m22-11q6 0 9 4 2-5 8-7m-26 32q4 0 7 3 1-4 6-6"/>
        <path opacity=".5" d="M269 55h50m-40 5h57m-140 65h83m-30 4h38m-64 9h23"/>
      </g>
      <path d="M213 117q14 3 32-1l-5 5h-22Zm14-2 1-23q7 7 10 21Z"/>
      {[338, 349, 354, 380, 396, 405].map((x,i) =>
        <path key={x} transform={`translate(${x} ${108 - i * 3}) scale(${[.55,.92,.46,.7,1,.6][i]})`}
          d="M-1 0v-9l-10 2 7-9-5 1 7-10-4 1 6-14 6 14-4-1 7 10-5-1 7 9-10-2v9Z" />)}
    </svg>
  )
}
