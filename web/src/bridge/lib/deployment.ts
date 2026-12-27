/**
 * The deployment settings the console points to. The bridge reads them at start, so
 * each is changed in the deployment and the bridge restarted.
 */
export type DeploymentSetting = 'api_token' | 'public_url' | 'sendspin_server_url';

/** Where `setting` is set, for the middle of a sentence. */
export function whereToSet(setting: DeploymentSetting): string {
  return `${setting} in the Home Assistant app's configuration, or STREAMLINE_${setting.toUpperCase()} for a container`;
}

/** Why `change` is not offered on a bridge whose deployment sets no token, and where it is set. */
export function tokenNeeded(change: string): string {
  return `${change} needs the bridge API token. Set ${whereToSet('api_token')}, then restart the bridge.`;
}
