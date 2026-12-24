import type { ContributionRuleSummaryView } from '../../types/api';

/** A `<details>` disclosure with the rules in force (`GET /community/contributions/config`). */
export function HowPointsWork({ rules }: { rules: ContributionRuleSummaryView[] }) {
  return (
    <details className="lb-how" data-slot="how-points-work">
      <summary className="lb-how-summary text-sm font-medium text-text-strong">How points work</summary>
      <div className="mt-3 flex flex-col gap-3 text-sm text-text-muted">
        <p className="m-0">
          Points are recorded only for activity someone else confirmed: a check-in at a completed
          event, a talk you gave, a volunteer task an organizer marked complete, a question answered
          during the event and a topic proposal moderators accepted. At each event only your highest
          presence counts: a main talk, otherwise a co-speaker talk, otherwise attendance. Organizers
          can also record organizer duty and special contributions. When an activity stops
          qualifying, its points are removed.
        </p>
        {rules.length > 0 ? (
          <div className="wave5-table-wrapper" tabIndex={0} role="region" aria-label="Points per activity">
            <table className="wave5-table">
              <thead>
                <tr>
                  <th scope="col">Activity</th>
                  <th scope="col">Points</th>
                  <th scope="col">Recorded</th>
                </tr>
              </thead>
              <tbody>
                {rules.map((rule) => (
                  <tr key={rule.kind}>
                    <th scope="row">{rule.label}</th>
                    <td className="font-mono tabular-nums">
                      {rule.points === null ? 'Decided by an organizer' : rule.points}
                    </td>
                    <td>{rule.automatic ? 'Automatically' : 'By an organizer'}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : (
          <p className="m-0">The points table is unavailable right now.</p>
        )}
      </div>
    </details>
  );
}
