import type { UseQueryResult } from '@tanstack/preact-query';
import { Button, Notice } from 'linen';
import { errorMessage } from './errors';

/** Offer a retry on failure. Screens that keep old data can name what is stale. */
export function ReadNotice({
  read,
  name,
  stale,
}: {
  read: UseQueryResult<unknown>;
  name: string;
  stale?: string;
}) {
  if (!read.isError) return null;
  const title = read.data === undefined ? `The ${name} did not load.` : stale;
  if (!title) return null;
  return (
    <Notice
      tone="danger"
      title={title}
      description={errorMessage(read.error)}
      action={
        <Button busy={read.isFetching} onClick={() => void read.refetch()}>
          Try again
        </Button>
      }
    />
  );
}
