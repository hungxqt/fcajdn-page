import { useState } from 'react';
import { cleanup, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TagMultiSelect } from './TagMultiSelect';
import { normalizeTopicTagClient } from '../../lib/validation';
import type { TagSuggestionView } from '../../types/api';

const SUGGESTIONS: TagSuggestionView[] = [
  { slug: 'aws-serverless', label: 'AWS Serverless' },
  { slug: 'containers-eks', label: 'Containers & EKS' },
  { slug: 'rust-backend', label: 'Rust & Backend' },
];

function Harness({
  initial = [],
  onChangeSpy,
}: {
  initial?: string[];
  onChangeSpy?: (next: string[]) => void;
}) {
  const [tags, setTags] = useState<string[]>(initial);
  return (
    <TagMultiSelect
      id="test-tags"
      label="Focus tags"
      value={tags}
      suggestions={SUGGESTIONS}
      onChange={(next) => {
        setTags(next);
        onChangeSpy?.(next);
      }}
      hint="Up to 8 tags"
    />
  );
}

describe('TagMultiSelect', () => {
  afterEach(() => {
    cleanup();
  });

  it('normalizes spaces/underscores to lowercase kebab-case and deduplicates', async () => {
    const spy = vi.fn();
    const user = userEvent.setup();
    render(<Harness onChangeSpy={spy} />);

    const input = screen.getByLabelText('Focus tags');
    await user.type(input, '  AWS_Serverless  {Enter}');
    expect(spy).toHaveBeenLastCalledWith(['aws-serverless']);
    expect(screen.getByText('1 / 8')).toBeInTheDocument();

    // Re-adding duplicate slug does not increase count.
    await user.type(input, 'aws-serverless{Enter}');
    expect(screen.getByText('1 / 8')).toBeInTheDocument();
  });

  it('allows adding via suggestion pill and removing via chip button', async () => {
    const user = userEvent.setup();
    render(<Harness />);

    await user.click(screen.getByRole('button', { name: '+ Containers & EKS' }));
    expect(screen.getByText('1 / 8')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'Remove tag Containers & EKS' }),
    ).toBeInTheDocument();

    await user.click(
      screen.getByRole('button', { name: 'Remove tag Containers & EKS' }),
    );
    expect(screen.getByText('0 / 8')).toBeInTheDocument();
  });

  it('shows accessible validation alert on invalid characters or >8 tags', async () => {
    const user = userEvent.setup();
    render(
      <Harness
        initial={[
          'tag-01',
          'tag-02',
          'tag-03',
          'tag-04',
          'tag-05',
          'tag-06',
          'tag-07',
          'tag-08',
        ]}
      />,
    );

    const input = screen.getByLabelText('Focus tags');
    expect(screen.getByRole('button', { name: '+ AWS Serverless' })).toBeDisabled();

    await user.type(input, 'tag-09');
    await user.keyboard('{Enter}');
    expect(screen.getByRole('alert')).toHaveTextContent('at most 8 tags');
  });

  it('validates canonical slug helper directly', () => {
    expect(normalizeTopicTagClient('  AI   ML---Bedrock ')).toEqual({
      ok: true,
      value: 'ai-ml-bedrock',
    });
    expect(normalizeTopicTagClient('-bad').ok).toBe(false);
    expect(normalizeTopicTagClient('a').ok).toBe(false);
  });
});
