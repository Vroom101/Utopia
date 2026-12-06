/**
 * Provisioning performs Account and Seat configuration only.
 * Executed trades are reported separately by the receipt verifier.
 */
export function configurationOnlyU2Status() {
  return { status: 'CONFIGURED_ONLY_OPERATION_SUITE_PENDING', completedPositiveDirections: 0 } as const;
}
