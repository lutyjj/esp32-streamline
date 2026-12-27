import {
  type Condition,
  LinenProvider,
  type Place,
  Shell,
  ToastProvider,
  UnsavedChangesGuard,
} from 'linen';
import type { ComponentProps, ComponentType, ReactNode } from 'react';
import icon from '../icon.svg';
import { CredentialDialog } from './CredentialDialog';
import type { Peer } from './http';
import { hashNavigation, useEntry } from './navigation';
import { ThemeChoice } from './ThemeChoice';
import { PeerContext } from './writeFailure';

/** What surrounds a console: its links, toasts and drafts, and the dialog that unlocks its writes. */
export function Console({
  peer,
  credential,
  children,
}: {
  peer: Peer;
  credential: ComponentProps<typeof CredentialDialog>;
  children: ReactNode;
}) {
  return (
    <LinenProvider navigation={hashNavigation}>
      <PeerContext.Provider value={peer}>
        <ToastProvider>
          <UnsavedChangesGuard>{children}</UnsavedChangesGuard>
          <CredentialDialog {...credential} />
        </ToastProvider>
      </PeerContext.Provider>
    </LinenProvider>
  );
}

/** A place of a console, with the screen it shows. */
export interface ConsolePlace extends Place {
  Screen: ComponentType;
}

/** The frame around the screen of the place on the page. */
export function ConsoleShell({
  label,
  home,
  name = home,
  places,
  storageKey,
  conditions,
}: {
  label: string;
  /** The console's own name. */
  home: string;
  /** What the rail shows in its place, such as the name of the device. */
  name?: string;
  places: readonly [ConsolePlace, ...ConsolePlace[]];
  storageKey: string;
  conditions: Condition[];
}) {
  const { href, Screen } = useEntry(places);
  const mark = <img src={icon} alt="" className="size-5" />;
  return (
    <Shell
      label={label}
      places={places}
      home={{ href: places[0].href, label: home }}
      wordmark={
        <span className="flex items-center gap-2 font-display text-md font-semibold">
          {mark}
          {name}
        </span>
      }
      mark={mark}
      storageKey={storageKey}
      screen={href.slice(1)}
      conditions={conditions}
      foot={<ThemeChoice />}
    >
      <Screen />
    </Shell>
  );
}
