import { useQuery } from '@tanstack/preact-query';
import { type Condition, Elapsed } from 'linen';
import { AudioLines, Disc3, Settings } from 'lucide-react';
import { Console, ConsoleShell } from '../../shared/Console';
import { queryClient } from '../../shared/queries';
import { whereToSet } from '../lib/deployment';
import { unlockWithToken } from '../state/access';
import { statusQuery } from '../state/queries';
import { RecordingsScreen } from './recordings/RecordingsScreen';
import { SettingsScreen } from './settings/SettingsScreen';
import { SourcesScreen } from './sources/SourcesScreen';

/** The bridge console's places, in the order the journey reaches them. */
const PLACES = [
  { href: '/sources', label: 'Sources', icon: AudioLines, Screen: SourcesScreen },
  { href: '/recordings', label: 'Recordings', icon: Disc3, Screen: RecordingsScreen },
  { href: '/settings', label: 'Settings', icon: Settings, Screen: SettingsScreen },
] as const;

export function App() {
  return (
    <Console
      peer="bridge"
      credential={{
        title: 'Unlock the bridge',
        description: `Changes on this bridge need its API token, set as ${whereToSet('api_token')}. This tab keeps it until you lock or close it.`,
        label: 'Bridge API token',
        rejected: 'The bridge did not accept this token. Check it and try again.',
        verify: unlockWithToken,
      }}
    >
      <BridgeConsole />
    </Console>
  );
}

function BridgeConsole() {
  return (
    <ConsoleShell
      label="Bridge console"
      home="StreamLine bridge"
      places={PLACES}
      storageKey="streamline:bridge-rail"
      conditions={useContactConditions()}
    />
  );
}

/** While status reads fail, every screen says the bridge is away, and since when once it had answered. */
function useContactConditions(): Condition[] {
  const status = useQuery(statusQuery, queryClient);
  if (!status.isError) return [];
  const since = status.data === undefined ? null : status.dataUpdatedAt;
  return [
    {
      id: 'contact',
      tone: 'danger',
      title: 'The bridge is not answering.',
      description: (
        <>
          Live values are unavailable until it does. The console keeps trying.
          {since !== null && (
            <>
              {' '}
              <Elapsed since={since} />
            </>
          )}
        </>
      ),
    },
  ];
}
