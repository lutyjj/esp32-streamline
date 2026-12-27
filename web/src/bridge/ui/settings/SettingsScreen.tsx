import { useQuery } from '@tanstack/preact-query';
import { Content, SectionNav } from 'linen';
import { useEntry } from '../../../shared/navigation';
import { queryClient } from '../../../shared/queries';
import { ReadNotice } from '../../../shared/ReadNotice';
import { statusQuery } from '../../state/queries';
import { ScreenTop } from '../ScreenTop';
import { BrowserSection } from './BrowserSection';
import { DeploymentSection } from './DeploymentSection';
import { SecuritySection } from './SecuritySection';

const SECTIONS = [
  { href: '/settings/security', label: 'Audio security' },
  { href: '/settings/deployment', label: 'Deployment' },
  { href: '/settings/browser', label: 'This browser' },
] as const;

export function SettingsScreen() {
  const { href } = useEntry(SECTIONS);
  const status = useQuery(statusQuery, queryClient);
  return (
    <>
      <ScreenTop title="Settings" />
      <SectionNav label="Settings" sections={SECTIONS} />
      <Content>
        {href === '/settings/browser' ? (
          <BrowserSection />
        ) : !status.data ? (
          <ReadNotice read={status} name="bridge status" />
        ) : href === '/settings/deployment' ? (
          <DeploymentSection known={status.data} />
        ) : (
          <SecuritySection known={status.data} />
        )}
      </Content>
    </>
  );
}
