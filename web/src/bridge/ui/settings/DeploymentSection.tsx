import { Card, CardBody, CardHead, Fact, Facts } from 'linen';
import type { BridgeStatus } from '../../../generated/bridge';
import { type DeploymentSetting, whereToSet } from '../../lib/deployment';

/** A value the deployment leaves unset, and where it is set. */
function Unset({ setting, state = 'Not set' }: { setting: DeploymentSetting; state?: string }) {
  return (
    <>
      {state}
      <span className="block text-sm text-text-secondary">
        Set {whereToSet(setting)}, then restart the bridge.
      </span>
    </>
  );
}

/** What the bridge's deployment sets, read here and changed there. */
export function DeploymentSection({ known }: { known: BridgeStatus }) {
  return (
    <Card>
      <CardHead
        title="Deployment"
        description="The bridge reads these when it starts. Change them in its deployment, then restart it."
      />
      <CardBody>
        <Facts>
          <Fact name="API token">
            {known.api_token_configured ? 'Set' : <Unset setting="api_token" />}
          </Fact>
          <Fact name="Public address" mono={known.public_url !== ''}>
            {known.public_url || <Unset setting="public_url" />}
          </Fact>
          <Fact name="Music Assistant" mono={known.sendspin.enabled}>
            {known.sendspin.enabled ? (
              known.sendspin.server_url
            ) : (
              <Unset setting="sendspin_server_url" state="Off" />
            )}
          </Fact>
          <Fact name="Audio port">{known.transport.port}</Fact>
          <Fact name="Version">{known.bridge_version}</Fact>
        </Facts>
      </CardBody>
    </Card>
  );
}
