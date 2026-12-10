#!/usr/bin/env bash
# Deploys a srv host to your AWS account, or updates one. See deploy/aws/README.md.
#
#   deploy/aws/deploy.sh --profile NAME --region REGION --admin FINGERPRINT [--stack NAME] [--budget-email ADDRESS]
#   deploy/aws/deploy.sh destroy --profile NAME --region REGION [--stack NAME]
#
# Run it again to update. It always asks before changing anything.
set -euo pipefail

command=deploy
if [[ "${1:-}" == destroy ]]; then
  command=destroy
  shift
fi

profile="" region="" stack=srv admin="" budget_email=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --profile) profile="$2"; shift 2 ;;
    --region) region="$2"; shift 2 ;;
    --stack) stack="$2"; shift 2 ;;
    --admin) admin="$2"; shift 2 ;;
    --budget-email) budget_email="$2"; shift 2 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

fail() { echo "error: $*" >&2; exit 1; }

# Which account this touches is never left to chance: no default profile, and nothing from the
# environment, which the AWS CLI would otherwise prefer to --profile.
[[ -n "$profile" ]] || fail "say which AWS account to use, with --profile. There's deliberately no default."
[[ -n "$region" ]] || fail "say which region to use, with --region. Aurora DSQL has to be available there."
unset AWS_PROFILE AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN AWS_DEFAULT_PROFILE
export AWS_PROFILE="$profile" AWS_REGION="$region" AWS_DEFAULT_REGION="$region"

for tool in aws openssl; do
  command -v "$tool" >/dev/null || fail "$tool is needed"
done

identity=$(aws sts get-caller-identity --output text --query '[Account,Arn]') || fail "couldn't use the AWS profile \"$profile\""
account=${identity%%$'\t'*}
caller=${identity#*$'\t'}

confirm() {
  echo
  echo "  Account:  $account"
  echo "  As:       $caller"
  echo "  Profile:  $profile"
  echo "  Region:   $region"
  echo "  Stack:    $stack"
  echo
  echo "$1"
  read -r -p "Type the account number to carry on: " answer
  [[ "$answer" == "$account" ]] || fail "that isn't the account number, so nothing was changed"
}

if [[ "$command" == destroy ]]; then
  confirm "This deletes the stack. Your videos and database are kept, and go on costing a little, until you delete those too."
  bucket=$(aws cloudformation describe-stacks --stack-name "$stack" --query "Stacks[0].Outputs[?OutputKey=='MediaBucket'].OutputValue" --output text)
  database=$(aws cloudformation describe-stacks --stack-name "$stack" --query "Stacks[0].Outputs[?OutputKey=='DatabaseId'].OutputValue" --output text)
  aws cloudformation delete-stack --stack-name "$stack"
  aws cloudformation wait stack-delete-complete --stack-name "$stack"
  for parameter in secret origin-secret cdn-private-key; do
    aws ssm delete-parameter --name "/$stack/$parameter" 2>/dev/null || true
  done
  cat <<DONE

The stack is gone. These were kept, so nothing's lost by accident:

  Videos:    aws s3 rb "s3://$bucket" --force --profile "$profile" --region "$region"
  Database:  aws dsql delete-cluster --identifier "$database" --profile "$profile" --region "$region"
  Code:      s3://$stack-artifacts-$account, and the ECR repository $stack-convert
DONE
  exit 0
fi

[[ -n "$admin" ]] || fail "say whose account administers this host, with --admin. 'srv-host account' shows yours."
[[ "$admin" =~ ^[0-9a-f]{64}$ ]] || fail "--admin should be a fingerprint: 64 hex characters"
command -v docker >/dev/null || fail "docker is needed"
root=$(cd "$(dirname "$0")/../.." && pwd)

confirm "This creates or updates a srv host in this account. It costs nothing much while idle, but isn't free."

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo "==> Building, which takes a while the first time"
docker build -f "$root/deploy/aws/Dockerfile" --target lambda --output "type=local,dest=$work/lambda" "$root"
(cd "$work/lambda" && python3 -c "import zipfile; z = zipfile.ZipFile('../lambda.zip', 'w', zipfile.ZIP_DEFLATED); i = zipfile.ZipInfo('bootstrap'); i.external_attr = 0o755 << 16; i.compress_type = zipfile.ZIP_DEFLATED; z.writestr(i, open('bootstrap', 'rb').read()); z.close()")
docker build -f "$root/deploy/aws/Dockerfile" --target convert -t "$stack-convert" "$root"

echo "==> Uploading the code"
artifacts="$stack-artifacts-$account"
aws s3api head-bucket --bucket "$artifacts" 2>/dev/null || {
  if [[ "$region" == us-east-1 ]]; then
    aws s3api create-bucket --bucket "$artifacts" >/dev/null
  else
    aws s3api create-bucket --bucket "$artifacts" --create-bucket-configuration "LocationConstraint=$region" >/dev/null
  fi
  aws s3api put-public-access-block --bucket "$artifacts" --public-access-block-configuration BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=true,RestrictPublicBuckets=true
}
lambda_key="lambda-$(sha256sum "$work/lambda.zip" | cut -c1-16).zip"
aws s3 cp --no-progress "$work/lambda.zip" "s3://$artifacts/$lambda_key"

repository="$stack-convert"
aws ecr describe-repositories --repository-names "$repository" >/dev/null 2>&1 || aws ecr create-repository --repository-name "$repository" >/dev/null
registry="$account.dkr.ecr.$region.amazonaws.com"
aws ecr get-login-password | docker login --username AWS --password-stdin "$registry"
tag="$(docker image inspect "$stack-convert" --format '{{.Id}}' | sed 's/sha256://' | cut -c1-16)"
image="$registry/$repository:$tag"
docker tag "$stack-convert" "$image"
docker push --quiet "$image"

echo "==> Making sure the secrets exist"
# Kept in Parameter Store, encrypted. Never replaced once made, as that would sign everyone out, and
# stop links working. CloudFormation can't make encrypted parameters itself.
parameter() { aws ssm get-parameter --name "/$stack/$1" --with-decryption --query Parameter.Value --output text 2>/dev/null; }
store() { aws ssm put-parameter --name "/$stack/$1" --type SecureString --value "$2" >/dev/null; }

parameter secret >/dev/null || store secret "$(openssl rand -hex 32)"
origin_secret=$(parameter origin-secret) || {
  origin_secret=$(openssl rand -hex 32)
  store origin-secret "$origin_secret"
}
private_key=$(parameter cdn-private-key) || {
  private_key=$(openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 2>/dev/null)
  store cdn-private-key "$private_key"
}
public_key=$(openssl pkey -pubout <<<"$private_key")

echo "==> Deploying, which takes about ten minutes the first time, mostly CloudFront"
overrides=(
  "ArtifactBucket=$artifacts"
  "LambdaKey=$lambda_key"
  "ConvertImage=$image"
  "Admins=[\"$admin\"]"
  "CdnPublicKey=$public_key"
  "OriginSecret=$origin_secret"
)
[[ -z "$budget_email" ]] || overrides+=("BudgetEmail=$budget_email")
aws cloudformation deploy \
  --stack-name "$stack" \
  --template-file "$root/deploy/aws/template.yaml" \
  --capabilities CAPABILITY_IAM \
  --no-fail-on-empty-changeset \
  --parameter-overrides "${overrides[@]}"

address=$(aws cloudformation describe-stacks --stack-name "$stack" --query "Stacks[0].Outputs[?OutputKey=='Address'].OutputValue" --output text)
cat <<DONE

Your host is at $address

Connect to it from the desktop or phone app, as a remote host, with that address.
If something doesn't work, deploy/aws/README.md says where to look.
DONE
