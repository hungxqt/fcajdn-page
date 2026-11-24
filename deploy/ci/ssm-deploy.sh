#!/usr/bin/env bash
# Runs on the GitHub Actions runner (deploy job). Ships the deploy/ runtime bundle to S3, then runs
# `deploy/ci/ec2-apply.sh` on the EC2 host through SSM Run Command and streams back its output.
# No SSH, no inbound port: the host's SSM agent polls AWS (docs/CI_CD_PIPELINE.md §5).
#
# Required env: AWS_REGION EC2_INSTANCE_ID ARTIFACT_BUCKET IMAGE TAG
# Optional env: DEPLOY_USER (ec2-user) DEPLOY_REMOTE_DIR (fcajdn-page) DEPLOY_ENV_FILE (deploy/.env.prod)
#               DEPLOY_STORAGE_PROVIDER (minio|s3) DEPLOY_BASE_URL MAINTENANCE (true|false)
#               DEPLOY_TIMEOUT_SECONDS (2700)
set -euo pipefail

: "${AWS_REGION:?}" "${EC2_INSTANCE_ID:?}" "${ARTIFACT_BUCKET:?}" "${IMAGE:?}" "${TAG:?}"
deploy_user="${DEPLOY_USER:-ec2-user}"
remote_dir="${DEPLOY_REMOTE_DIR:-fcajdn-page}"
env_file="${DEPLOY_ENV_FILE:-deploy/.env.prod}"
timeout_s="${DEPLOY_TIMEOUT_SECONDS:-2700}"
run_key="${GITHUB_RUN_ID:-local}-${GITHUB_RUN_ATTEMPT:-1}"
bundle_key="bundles/${run_key}.tar.gz"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

echo "==> preflight: SSM agent on ${EC2_INSTANCE_ID}"
ping="$(aws ssm describe-instance-information \
  --filters "Key=InstanceIds,Values=${EC2_INSTANCE_ID}" \
  --query 'InstanceInformationList[0].PingStatus' --output text)"
[ "$ping" = "Online" ] || { echo "::error::SSM agent on ${EC2_INSTANCE_ID} is '${ping}', expected Online"; exit 1; }

echo "==> packaging deploy runtime bundle -> s3://${ARTIFACT_BUCKET}/${bundle_key}"
# Same runtime set as deploy/remote-deploy.sh, plus deploy/ci. Never env files, backups or artifacts.
tar -czf /tmp/deploy-bundle.tgz \
  deploy/docker-compose.prod.yml deploy/release.sh deploy/smoke.sh deploy/m5_gate.sh \
  deploy/restore.sh deploy/backup.sh deploy/backup-app.sh deploy/monitoring/queries.sql deploy/postgres deploy/nginx deploy/ci
aws s3 cp --only-show-errors /tmp/deploy-bundle.tgz "s3://${ARTIFACT_BUCKET}/${bundle_key}"

apply_args=(--image "$IMAGE" --tag "$TAG" --env-file "$env_file")
[ "${MAINTENANCE:-false}" = "true" ] && apply_args+=(--maintenance)
case "${DEPLOY_STORAGE_PROVIDER:-}" in
  minio) apply_args+=(--minio) ;;
  s3) apply_args+=(--s3) ;;
esac
[ -n "${DEPLOY_BASE_URL:-}" ] && apply_args+=(--base-url "$DEPLOY_BASE_URL")
q_args="$(printf ' %q' "${apply_args[@]}")"

# Executed by the deploy user's login shell, so docker group membership and $HOME apply.
user_script="set -euo pipefail
mkdir -p $(printf '%q' "$remote_dir")
cd $(printf '%q' "$remote_dir")
aws s3 cp --only-show-errors --region $(printf '%q' "$AWS_REGION") $(printf '%q' "s3://${ARTIFACT_BUCKET}/${bundle_key}") /tmp/deploy-bundle-${run_key}.tgz
tar -xzf /tmp/deploy-bundle-${run_key}.tgz
rm -f /tmp/deploy-bundle-${run_key}.tgz
chmod +x deploy/*.sh deploy/ci/*.sh deploy/nginx/*.sh deploy/postgres/*.sh
bash deploy/ci/ec2-apply.sh${q_args}"

host_script="set -eu
runuser -l $(printf '%q' "$deploy_user") -c 'bash -s' <<'__FCAJ_DEPLOY__'
${user_script}
__FCAJ_DEPLOY__"

params="$(jq -n --arg s "$host_script" --arg t "$timeout_s" \
  '{commands: ($s | split("\n")), executionTimeout: [$t]}')"

echo "==> sending SSM command (${IMAGE})"
cmd_id="$(aws ssm send-command \
  --instance-ids "$EC2_INSTANCE_ID" \
  --document-name AWS-RunShellScript \
  --comment "deploy ${TAG} run ${run_key}" \
  --parameters "$params" \
  --timeout-seconds 120 \
  --output-s3-bucket-name "$ARTIFACT_BUCKET" \
  --output-s3-key-prefix "ssm-output" \
  --query Command.CommandId --output text)"
echo "command id: ${cmd_id}"

status="Pending"
deadline=$(( $(date +%s) + timeout_s + 300 ))
while :; do
  sleep 10
  status="$(aws ssm get-command-invocation --command-id "$cmd_id" --instance-id "$EC2_INSTANCE_ID" \
    --query Status --output text 2>/dev/null || echo Pending)"
  case "$status" in
    Pending|InProgress|Delayed) ;;
    *) break ;;
  esac
  [ "$(date +%s)" -lt "$deadline" ] || { echo "::error::timed out waiting for SSM command ${cmd_id}"; break; }
  echo "  ... ${status}"
done

# Full output lives in S3 (the API truncates at 24 KB).
out_prefix="s3://${ARTIFACT_BUCKET}/ssm-output/${cmd_id}/${EC2_INSTANCE_ID}/awsrunShellScript/0.awsrunShellScript"
echo "::group::host stdout"
aws s3 cp --only-show-errors "${out_prefix}/stdout" - 2>/dev/null \
  || aws ssm get-command-invocation --command-id "$cmd_id" --instance-id "$EC2_INSTANCE_ID" \
       --query StandardOutputContent --output text
echo "::endgroup::"
echo "::group::host stderr"
aws s3 cp --only-show-errors "${out_prefix}/stderr" - 2>/dev/null || true
echo "::endgroup::"

aws s3 rm --only-show-errors "s3://${ARTIFACT_BUCKET}/${bundle_key}" || true

if [ "$status" != "Success" ]; then
  echo "::error::deploy on ${EC2_INSTANCE_ID} finished with status '${status}' (SSM command ${cmd_id})"
  exit 1
fi
echo "==> deploy succeeded: ${IMAGE}"
