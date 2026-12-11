/** Why something failed, in terms the person can act on. */
export function friendlyError(e: unknown): string {
  const message = e instanceof Error ? e.message : String(e);
  if (/meant for a different host/.test(message)) {
    return "This host's public address doesn't match the address you used. Connect using the address in its public_url setting, or ask whoever runs it to update that setting.";
  }
  if (/too far from this host's clock/.test(message)) {
    return "Your device's clock is more than five minutes off from this host's. Check your date and time settings, then try again.";
  }
  // Only what the network stack reports: our own messages mention TLS and HTTPS too.
  if (/SSLException|SSLHandshake|SSLProtocol|CertPathValidator|NSURLErrorSecure/.test(message)) {
    return "Couldn't make a secure connection. If this host doesn't use HTTPS, type its address with http:// at the start.";
  }
  if (/UnknownHost|ConnectException|SocketTimeout|Unable to resolve|fetch failed|Network request failed|NSURLError/i.test(message)) {
    return "Couldn't reach the host. Check the address and your connection.";
  }
  return message;
}
