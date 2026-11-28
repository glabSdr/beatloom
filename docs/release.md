# Releasing Beatloom

## One-time setup

1. **S3 bucket** with static website hosting and public read:

   ```sh
   aws s3api create-bucket --bucket <bucket> --region <region> --create-bucket-configuration LocationConstraint=<region>
   aws s3api put-public-access-block --bucket <bucket> --public-access-block-configuration \
     BlockPublicAcls=true,IgnorePublicAcls=true,BlockPublicPolicy=false,RestrictPublicBuckets=false
   aws s3api put-bucket-policy --bucket <bucket> --policy '{
     "Version": "2012-10-17",
     "Statement": [{ "Sid": "PublicRead", "Effect": "Allow", "Principal": "*",
                     "Action": "s3:GetObject", "Resource": "arn:aws:s3:::<bucket>/*" }]}'
   aws s3 website s3://<bucket>/ --index-document index.html
   ```

   The site is then served at `http://<bucket>.s3-website-<region>.amazonaws.com` (the exact form
   depends on the region). HTTPS with a custom domain (CloudFront) is an optional later step.

2. **An IAM user for CI** with `s3:PutObject`, `s3:GetObject`, `s3:DeleteObject` and
   `s3:ListBucket` on that bucket only.

3. **GitHub repository settings** (the repository must be public, because the `windows-11-arm`
   runner exists only for public repositories):
   - Secrets: `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`.
   - Variables: `AWS_REGION`, `S3_BUCKET`, `SITE_URL` (the website URL above, without a trailing
     slash), and optionally `WINDOWS_ARM_RUNNER` (defaults to `windows-11-arm`; set
     `windows-11-vs2026-arm` to move to the newer image).

## Cutting a release

1. Bump `version` in the root `Cargo.toml` (`[workspace.package]`) and commit.
2. `git tag v0.1.0 && git push origin v0.1.0`.

   The tag must equal the Cargo.toml version, or the release stops at the first job.
3. The **Release** workflow:
   - builds and tests on six runners;
   - publishes the seven installers plus `SHA256SUMS` under `/releases/0.1.0/`;
   - verifies every file over HTTP;
   - moves `/releases/latest.json`;
   - redeploys the site.

Pre-release tags (`v0.2.0-beta.1`) publish under their own version directory but never move
`latest.json`. A version that is already published cannot be published again: bump the version.

## Local checks

```sh
python3 -m unittest discover -s scripts/release/tests       # release scripts (stdlib only)
cargo test -p beatloom site_audit                           # site: tokens, contrast, links, weight
python3 scripts/release/build_site.py                       # → dist/site
python3 -m http.server -d dist/site 8080                    # preview at http://localhost:8080
scripts/release/package-deb.sh 0.1.0 amd64 target/release/beatloom dist/out   # on Debian/Ubuntu
```

## Manual checks per release

- REL-M1. Fresh Ubuntu 24.04 x64 VM: `sudo apt install ./beatloom_<v>_amd64.deb` installs WebKitGTK and the app starts from the menu. Repeat with the arm64 deb on an ARM machine.
- REL-M2. Fedora (x86_64 and aarch64): `sudo dnf install ./beatloom-<v>-<arch>.rpm` installs and starts.
- REL-M3. An Apple Silicon Mac and an Intel Mac: the same universal dmg installs. The first launch works with right-click → Open, and the app runs natively on both (Activity Monitor → Kind: Apple / Intel). Recording asks for microphone permission.
- REL-M4. Windows x64: the x64 setup.exe installs past SmartScreen (More info → Run anyway); the Start-menu entry starts Beatloom; Apps & Features lists it and uninstalls it. On Windows on ARM: the arm64 setup.exe installs and runs natively (Task Manager → Architecture: ARM64).
- REL-M5. Open the site in a fresh browser: the version badge shows the new version. Your platform's row is highlighted and the others are still shown. With JavaScript disabled, every section and link still works.
- REL-M6. After a second release: the previous `/releases/<old>/` links still download.

## Local test builds

Not a release: `scripts/dev/build-local.sh` writes `beatloom-<v>-local.<N>-*` archives, `SHA256SUMS` and `TEST-CHECKLIST.md` to `dist/` for manual testing (see `docs/decisions.md`). A tag containing "local" is rejected by `version_from_tag`, so these names can never reach the release pipeline.
