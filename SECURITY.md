# Security

## Reporting a problem
Please report security problems privately, using **Report a vulnerability** on this repository's [Security page](https://github.com/SatelliteDish/srv-video/security), rather than in a public issue.

Include what someone could do, and how to reproduce it. You'll get a reply as soon as possible. srv is maintained by one person, so there's no set response time.

## Supported versions
Only the latest release gets security fixes.

## What to know when running a host
- srv hasn't had an outside security audit.
- Use [HTTPS](for-users/hosting/https.md) for any host that others can reach.
- ffmpeg reads the files people upload, which makes it the riskiest part of a host. It has limits on time and memory and can only read local files, but it isn't otherwise isolated unless you run srv in Docker or on AWS. Only let people you trust upload, and prefer those two setups on a machine holding anything private.
- Any website can show a host's public feeds and videos to its visitors. If a host is only reachable on your own network, a site you visit can still read its public feeds through your browser, if it knows the address. Use a [private feed](for-users/hosting/access.md) for anything that shouldn't be seen.
- [Moving to another device](for-users/other-devices.md) is encrypted between the two devices, but whoever has the code can take what's being sent. Only show it to your own device.
- Your account's private key is your identity, and can't be reset if it's lost or stolen.
