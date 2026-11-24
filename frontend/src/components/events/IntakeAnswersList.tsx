import { Badge } from '../ui/Card';
import type { ApplicationAnswerView } from '../../types/api';

function formatAnswerValue(answer: ApplicationAnswerView): string {
  if (typeof answer.value === 'boolean') {
    return answer.value ? 'Yes' : 'No';
  }
  if (Array.isArray(answer.value)) {
    return answer.value.join(', ');
  }
  return answer.value;
}

export function IntakeAnswersList({
  answers,
  heading = 'Custom question responses',
}: {
  answers: ApplicationAnswerView[];
  heading?: string;
}) {
  if (!answers || answers.length === 0) return null;

  return (
    <div className="ui-flex ui-flex-col ui-gap-3" data-slot="intake-answers-list">
      <div className="text-xs font-medium uppercase tracking-wide text-text-subtle">
        {heading}
      </div>
      <dl className="ui-m-0 grid grid-cols-1 gap-3">
        {answers.map((answer) => (
          <div
            key={answer.question_id}
            className="rounded-md border border-solid border-border-hairline bg-surface-subtle p-3"
          >
            <dt className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 text-xs font-medium text-text-subtle">
              <span className="text-text-default">{answer.label}</span>
              {answer.status === 'archived' ? (
                <Badge tone="outline">Archived question</Badge>
              ) : null}
            </dt>
            <dd className="ui-m-0 ui-mt-1 whitespace-pre-wrap break-words text-sm text-text-strong">
              {formatAnswerValue(answer)}
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}
