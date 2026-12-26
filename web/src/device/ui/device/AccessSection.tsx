import { useMutation } from '@tanstack/preact-query';
import {
  Button,
  Card,
  CardHead,
  Checkbox,
  ConfirmDialog,
  ShownOnce,
  useToast,
  useUnsavedChanges,
} from 'linen';
import { useState } from 'react';
import { queryClient } from '../../../shared/queries';
import { WriteFailure } from '../../../shared/WriteFailure';
import { generateAdminKey } from '../../lib/adminKey';
import { changeAdminKey } from '../../state/access';

/**
 * The device's admin key. A new one is made here and shown once; it replaces
 * the old one only when saved, and only once the owner says it is kept
 * outside this console.
 */
export function AccessSection() {
  const toast = useToast();
  const [next, setNext] = useState<string | null>(null);
  const [kept, setKept] = useState(false);
  const change = useMutation(
    {
      mutationFn: (key: string) => changeAdminKey(key),
      onSuccess: (done) => {
        if (!done) return;
        setNext(null);
        toast.show({ text: 'The device takes the new admin key now.' });
      },
    },
    queryClient,
  );
  // An unsaved key may already sit in a password manager in place of the old one.
  useUnsavedChanges(next !== null, { name: 'the new admin key', pending: change.isPending });

  return (
    <Card>
      <CardHead
        title="Admin key"
        description="Every change needs it; reading stays open on your network. Replace it when someone else may have it."
      >
        <Button
          onClick={() => {
            change.reset();
            setKept(false);
            setNext(generateAdminKey());
          }}
        >
          Replace admin key
        </Button>
      </CardHead>
      <ConfirmDialog
        open={next !== null}
        onOpenChange={() => setNext(null)}
        title="Replace the admin key"
        confirmLabel="Save new key"
        disabled={!kept}
        onConfirm={() => change.mutateAsync(next ?? '').catch(() => undefined)}
      >
        <ShownOnce
          title="New admin key"
          description="Keep it in a password manager, then save it here."
          label="New admin key"
          secret={next ?? ''}
          copyLabel="Copy key"
          lost="Until it is saved the old key stays in use. Once saved, a lost key needs a reflash."
        />
        <Checkbox checked={kept} onCheckedChange={setKept}>
          I saved the new key outside this console
        </Checkbox>
        {change.error && (
          <WriteFailure failed="The device kept its admin key." error={change.error} />
        )}
      </ConfirmDialog>
    </Card>
  );
}
