import { effect, untracked } from '@preact/signals';
import { useToast } from 'linen';
import { AudioLines, Cpu, Waypoints, Wrench } from 'lucide-react';
import { useEffect } from 'react';
import { Console, ConsoleShell } from '../../shared/Console';
import { navigate, usePathname } from '../../shared/navigation';
import { unlockWithKey } from '../state/access';
import { UPDATE_OPERATION } from '../state/connection';
import { connection, joinUntaken, restartSettled, status } from '../state/device';
import { untakenJoinNews } from '../state/join';
import { updateNews } from '../state/ota';
import { AudioScreen } from './audio/AudioScreen';
import { BridgeScreen } from './bridge/BridgeScreen';
import { deviceConditions, UPDATES_PATH } from './DeviceConditions';
import { DeviceScreen } from './device/DeviceScreen';
import { MaintenanceScreen } from './maintenance/MaintenanceScreen';
import { Handoff } from './onboarding/Handoff';
import { Onboarding } from './onboarding/Onboarding';

/** The device console's places, in the order the journey reaches them. */
const PLACES = [
  { href: '/audio', label: 'Audio', icon: AudioLines, Screen: AudioScreen },
  { href: '/bridge', label: 'Bridge', icon: Waypoints, Screen: BridgeScreen },
  { href: '/device', label: 'Device', icon: Cpu, Screen: DeviceScreen },
  { href: '/maintenance', label: 'Maintenance', icon: Wrench, Screen: MaintenanceScreen },
] as const;

export function App() {
  return (
    <Console
      peer="device"
      credential={{
        title: 'Unlock settings',
        description:
          "Settings change only with this device's admin key, which you saved when you set it up. A lost key needs a reflash.",
        label: 'Admin key',
        username: 'admin',
        remember: 'Remember on this browser',
        rejected: 'The device did not accept this key. Check it and try again.',
        verify: unlockWithKey,
      }}
    >
      <DeviceConsole />
    </Console>
  );
}

/** The frame the device's mode and the connection call for. */
function DeviceConsole() {
  const name = status.value?.device_name;
  useEffect(() => {
    document.title = name ? `${name} · StreamLine` : 'StreamLine';
  }, [name]);
  useRestartToasts();
  useUntakenJoinToasts();
  useServedConsole();

  const now = connection.value;
  if (now.phase === 'handoff')
    return <Handoff handoff={now.handoff} last={now.seen?.status ?? null} />;
  if (status.value?.mode === 'setup') return <Onboarding />;
  return (
    <ConsoleShell
      label="Device console"
      home="StreamLine"
      name={name || undefined}
      places={PLACES}
      storageKey="streamline:rail"
      conditions={deviceConditions()}
    />
  );
}

/** Says once that a Wi-Fi change never reached the device, which stayed where it was. */
function useUntakenJoinToasts() {
  const toast = useToast();
  useEffect(
    () =>
      effect(() => {
        const untaken = joinUntaken.value;
        if (!untaken) return;
        joinUntaken.value = null;
        untracked(() => toast.show({ text: untakenJoinNews(untaken), sticky: true }));
      }),
    [toast],
  );
}

/** A page from another image reloads onto Updates, once a draft lets it go. */
function useServedConsole() {
  const path = usePathname();
  const replaced = connection.value.phase === 'replaced';
  useEffect(() => {
    if (!replaced) return;
    if (path === UPDATES_PATH) window.location.reload();
    else navigate(UPDATES_PATH);
  }, [replaced, path]);
}

/** Says once that a restart finished; the toast takes the news, so it is shown only once. */
function useRestartToasts() {
  const toast = useToast();
  useEffect(
    () =>
      effect(() => {
        const settled = restartSettled.value;
        if (!settled) return;
        restartSettled.value = null;
        untracked(() => {
          const news =
            settled.operation === UPDATE_OPERATION
              ? updateNews(settled)
              : { text: `Back online after ${settled.operation}.`, failure: false };
          toast.show({ text: news.text, sticky: news.failure });
        });
      }),
    [toast],
  );
}
