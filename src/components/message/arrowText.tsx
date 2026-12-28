import { FLIP_CLASS, arrowPieces } from '../../lib/arrowDir'
import { dirByText, isolateLtrRuns } from '../../lib/ltrIslands'

/** Plain-text counterpart of the markdown arrow pipeline for surfaces that never
 *  go through react-markdown (plan checklists, todo rows, queued text, plan-card
 *  previews): operands render as dir="ltr" spans and the arrow in `.md-arrow`,
 *  mirrored when the text itself runs RTL. The RTL decision comes from the text
 *  (dirByText) — the same rule rehypeArrowDirection applies to markdown — so no
 *  post-layout measuring is needed. Operands stay OUT of isolateLtrRuns: the
 *  dir=ltr span already orders them. */
export function ArrowText({ text, dir }: { text: string; dir?: 'rtl' | 'ltr' }) {
  const flow = dir ?? dirByText(text)
  return (
    <span>
      {arrowPieces(text).map((piece, i) => {
        if (piece.kind === 'arrow')
          return (
            <span
              key={i}
              className={flow === 'rtl' ? `md-arrow ${FLIP_CLASS}` : 'md-arrow'}
            >
              {piece.value}
            </span>
          )
        if (piece.kind === 'operand')
          return (
            <span key={i} className="md-op" dir="ltr">
              {piece.value}
            </span>
          )
        return <span key={i}>{isolateLtrRuns(piece.value)}</span>
      })}
    </span>
  )
}
