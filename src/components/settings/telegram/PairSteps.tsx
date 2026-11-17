/** The three-step path from "no bot" to "chatting from the phone", with the
 *  current step highlighted so the panel always says what to do next. */
export function PairSteps({
  hasBot,
  hasCode,
}: {
  hasBot: boolean
  hasCode: boolean
}) {
  const steps = [
    { n: 1, title: 'Add a bot', done: hasBot },
    { n: 2, title: 'Create a code', done: hasCode },
    { n: 3, title: 'Send it to the bot', done: false },
  ]
  const current = steps.findIndex((s) => !s.done)
  return (
    <ol className="telegram-steps" aria-label="Setup steps">
      {steps.map((s, i) => (
        <li
          key={s.n}
          className={`telegram-step${s.done ? ' done' : i === current ? ' current' : ''}`}
        >
          <span className="telegram-step-mark">{s.done ? '✓' : s.n}</span>
          <span className="telegram-step-title">{s.title}</span>
        </li>
      ))}
    </ol>
  )
}
