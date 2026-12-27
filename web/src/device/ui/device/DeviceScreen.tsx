import { Content, SectionNav } from 'linen';
import { useEntry } from '../../../shared/navigation';
import { ScreenTop } from '../ScreenTop';
import { AccessSection } from './AccessSection';
import { BrowserSection } from './BrowserSection';
import { HardwareSection } from './HardwareSection';
import { WifiSection } from './WifiSection';

const SECTIONS = [
  { href: '/device/wifi', label: 'Wi-Fi', Section: WifiSection },
  { href: '/device/hardware', label: 'Hardware', Section: HardwareSection },
  { href: '/device/access', label: 'Access', Section: AccessSection },
  { href: '/device/browser', label: 'This browser', Section: BrowserSection },
] as const;

export function DeviceScreen() {
  const { Section } = useEntry(SECTIONS);
  return (
    <>
      <ScreenTop title="Device" />
      <SectionNav label="Device" sections={SECTIONS} />
      <Content>
        <Section />
      </Content>
    </>
  );
}
