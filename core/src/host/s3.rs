//! Keeping a host's files in S3, or anything that speaks like it. Requests are signed here and sent
//! with a plain HTTP client, as this needs nothing else from AWS, and it blocks, like the database.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use reqwest::blocking::{Body, Client};
use rsa::{
    RsaPrivateKey,
    pkcs1::DecodeRsaPrivateKey as _,
    pkcs1v15::SigningKey,
    pkcs8::DecodePrivateKey as _,
    signature::{SignatureEncoding as _, Signer as _},
};
use rusty_s3::{
    Bucket, Credentials, S3Action, UrlStyle,
    actions::{CompleteMultipartUpload, CreateMultipartUpload, DeleteObjects, ListObjectsV2, ListParts, ObjectIdentifier},
};
use sha1::Sha1;
use std::{
    fs,
    io::{Read as _, Write as _},
    path::Path,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use super::config::{CdnConfig, S3Config};
use crate::{Error, Result, unix_now};

/// How long a request that's about to be sent stays signed for.
const REQUEST_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// The longest S3 allows a link to be good for.
const MAX_LINK_LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// Files up to this size go in one request, as anything over 5 GB has to go in parts anyway.
const WHOLE_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// The most parts S3 allows, less some room.
const MAX_FILE_PARTS: u64 = 9000;

/// How long to use a container's credentials before asking for them again. They last for hours, and
/// are replaced well before they run out.
const CREDENTIALS_FOR: Duration = Duration::from_secs(10 * 60);
/// Where a container on ECS finds out about itself.
const CONTAINER_METADATA: &str = "http://169.254.170.2";

fn io_error(message: String) -> Error {
    Error::Io(std::io::Error::other(message))
}

/// Shared, as making one has to read the system's certificates. Never times out overall, as large
/// files take a while.
fn client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| Client::builder().timeout(None).connect_timeout(Duration::from_secs(15)).build().expect("TLS is available"))
}

fn checked(response: reqwest::blocking::Response) -> Result<reqwest::blocking::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().unwrap_or_default();
    Err(io_error(format!("object storage answered {status}: {}", body.chars().take(300).collect::<String>())))
}

fn http(e: reqwest::Error) -> Error {
    io_error(format!("couldn't reach object storage: {e}"))
}

pub struct S3Store {
    bucket: Bucket,
    credentials: Credentials,
    cdn: Option<Cdn>,
}

/// Signs links to CloudFront, in its own format. See
/// <https://docs.aws.amazon.com/AmazonCloudFront/latest/DeveloperGuide/private-content-signed-urls.html>.
struct Cdn {
    url: String,
    key_id: String,
    key: SigningKey<Sha1>,
}

impl Cdn {
    fn new(config: &CdnConfig) -> Result<Self> {
        let invalid = |e: String| Error::Invalid(format!("the CDN's private key: {e}"));
        let key = RsaPrivateKey::from_pkcs8_pem(&config.private_key)
            .or_else(|_| RsaPrivateKey::from_pkcs1_pem(&config.private_key))
            .map_err(|e| invalid(e.to_string()))?;
        Ok(Self { url: config.url.trim_end_matches('/').to_string(), key_id: config.key_id.clone(), key: SigningKey::new(key) })
    }

    fn encoded(&self, bytes: &[u8]) -> String {
        // Base64, with what URLs can't carry swapped as CloudFront expects.
        STANDARD.encode(bytes).replace('+', "-").replace('=', "_").replace('/', "~")
    }

    fn signature(&self, policy: &str) -> String {
        self.encoded(&self.key.sign(policy.as_bytes()).to_vec())
    }

    /// A link to one file. Its policy goes unsaid, as CloudFront works it out from the link.
    fn link(&self, key: &str, expires: u64) -> String {
        let url = format!("{}/{key}", self.url);
        let policy = format!(r#"{{"Statement":[{{"Resource":"{url}","Condition":{{"DateLessThan":{{"AWS:EpochTime":{expires}}}}}}}]}}"#);
        format!("{url}?Expires={expires}&Signature={}&Key-Pair-Id={}", self.signature(&policy), self.key_id)
    }

    /// What to add to links to anything in a folder, so a playlist needs signing once rather than
    /// for each of its segments.
    fn folder_query(&self, folder: &str, expires: u64) -> String {
        let resource = format!("{}/{}/*", self.url, folder.trim_end_matches('/'));
        let policy = format!(r#"{{"Statement":[{{"Resource":"{resource}","Condition":{{"DateLessThan":{{"AWS:EpochTime":{expires}}}}}}}]}}"#);
        format!("Policy={}&Signature={}&Key-Pair-Id={}", self.encoded(policy.as_bytes()), self.signature(&policy), self.key_id)
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerCredentials {
    access_key_id: String,
    secret_access_key: String,
    /// Always there on AWS, though not everything that imitates it has one.
    #[serde(default)]
    token: String,
}

/// Where this container's role's credentials are, if it's in a container that has one.
fn container_credentials_url(var: impl Fn(&str) -> Option<String>) -> Option<String> {
    let var = |name| var(name).filter(|value| !value.is_empty());
    var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").map(|path| format!("{CONTAINER_METADATA}{path}")).or_else(|| var("AWS_CONTAINER_CREDENTIALS_FULL_URI"))
}

/// Credentials that have to be asked for, and asked for again, as they run out.
#[derive(Default)]
struct Refreshed(Mutex<Option<(Instant, Credentials)>>);

impl Refreshed {
    fn get(&self, url: &str, keep_for: Duration) -> Result<Credentials> {
        let mut current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, credentials)) = &*current
            && at.elapsed() < keep_for
        {
            return Ok(credentials.clone());
        }
        let asked = client().get(url).timeout(Duration::from_secs(5)).send().and_then(|r| r.error_for_status()).and_then(|r| r.text());
        let found = asked
            .map_err(|e| e.to_string())
            .and_then(|body| serde_json::from_str::<ContainerCredentials>(&body).map_err(|_| "the answer wasn't credentials".to_string()));
        match (found, &*current) {
            (Ok(c), _) => {
                let credentials = match c.token.as_str() {
                    "" => Credentials::new(c.access_key_id, c.secret_access_key),
                    _ => Credentials::new_with_token(c.access_key_id, c.secret_access_key, c.token),
                };
                *current = Some((Instant::now(), credentials.clone()));
                Ok(credentials)
            }
            // The old ones are still good for a while, so not being able to ask isn't a problem yet.
            (Err(_), Some((_, credentials))) => Ok(credentials.clone()),
            (Err(e), None) => Err(io_error(format!("couldn't get this container's AWS credentials: {e}"))),
        }
    }
}

/// A part of a file in S3, sent so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPart {
    pub number: u64,
    pub etag: String,
    pub size: u64,
}

impl S3Store {
    /// Cheap, except that in an AWS container it sometimes asks for credentials, which blocks.
    pub fn new(config: &S3Config) -> Result<Self> {
        let invalid = |what: String| Error::Invalid(format!("object storage settings: {what}"));
        let endpoint = config.endpoint.clone().unwrap_or_else(|| format!("https://s3.{}.amazonaws.com", config.region));
        let endpoint = endpoint.parse().map_err(|e| invalid(format!("the endpoint isn't a URL: {e}")))?;
        // Other services mostly want the bucket in the path, and AWS in the host name.
        let style = if config.path_style.unwrap_or(config.endpoint.is_some()) { UrlStyle::Path } else { UrlStyle::VirtualHost };
        let bucket = Bucket::new(endpoint, style, config.bucket.clone(), config.region.clone()).map_err(|e| invalid(e.to_string()))?;
        let credentials = match (&config.access_key, &config.secret_key) {
            (Some(key), Some(secret)) => match &config.session_token {
                Some(token) => Credentials::new_with_token(key, secret, token),
                None => Credentials::new(key, secret),
            },
            _ => match (Credentials::from_env(), container_credentials_url(|name| std::env::var(name).ok())) {
                (Some(credentials), _) => credentials,
                (None, Some(url)) => {
                    static CONTAINER: OnceLock<Refreshed> = OnceLock::new();
                    CONTAINER.get_or_init(Refreshed::default).get(&url, CREDENTIALS_FOR)?
                }
                (None, None) => return Err(invalid("no access key was given, here or in AWS_ACCESS_KEY_ID".into())),
            },
        };
        let cdn = config.cdn.as_ref().map(Cdn::new).transpose()?;
        Ok(Self { bucket, credentials, cdn })
    }

    pub fn put(&self, key: &str, bytes: &[u8], mime: &str) -> Result<()> {
        let url = self.bucket.put_object(Some(&self.credentials), key).sign(REQUEST_LIFETIME);
        checked(client().put(url).header("content-type", mime).body(bytes.to_vec()).send().map_err(http)?)?;
        Ok(())
    }

    pub fn put_file(&self, key: &str, path: &Path, mime: &str) -> Result<()> {
        let size = fs::metadata(path)?.len();
        if size <= WHOLE_FILE_BYTES {
            let url = self.bucket.put_object(Some(&self.credentials), key).sign(REQUEST_LIFETIME);
            let body = Body::sized(fs::File::open(path)?, size);
            checked(client().put(url).header("content-type", mime).body(body).send().map_err(http)?)?;
            return Ok(());
        }

        let id = self.start_parts(key, Some(mime))?;
        let result = self.put_parts(key, &id, path, size);
        if result.is_err() {
            let _ = self.abort_parts(key, &id);
        }
        result
    }

    fn put_parts(&self, key: &str, id: &str, path: &Path, size: u64) -> Result<()> {
        let part_size = WHOLE_FILE_BYTES.max(size.div_ceil(MAX_FILE_PARTS));
        let mut source = fs::File::open(path)?;
        let mut etags = Vec::new();
        for number in 1..=size.div_ceil(part_size) {
            let mut bytes = Vec::with_capacity(part_size as usize);
            (&mut source).take(part_size).read_to_end(&mut bytes)?;
            let url = self.part_url(key, id, number, REQUEST_LIFETIME);
            let response = checked(client().put(url).body(bytes).send().map_err(http)?)?;
            let etag = response.headers().get("etag").and_then(|v| v.to_str().ok()).ok_or_else(|| io_error("object storage gave no etag".into()))?;
            etags.push(etag.to_string());
        }
        self.finish_parts(key, id, &etags)
    }

    pub fn fetch_to(&self, key: &str, path: &Path) -> Result<()> {
        let url = self.bucket.get_object(Some(&self.credentials), key).sign(REQUEST_LIFETIME);
        let mut response = checked(client().get(url).send().map_err(http)?)?;
        let mut file = fs::File::create(path)?;
        response.copy_to(&mut file).map_err(http)?;
        file.flush()?;
        Ok(())
    }

    /// The first `length` bytes of a file.
    pub fn head(&self, key: &str, length: usize) -> Result<Vec<u8>> {
        let url = self.bucket.get_object(Some(&self.credentials), key).sign(REQUEST_LIFETIME);
        let response = checked(client().get(url).header("range", format!("bytes=0-{}", length.saturating_sub(1))).send().map_err(http)?)?;
        Ok(response.bytes().map_err(http)?.to_vec())
    }

    pub fn delete(&self, key: &str) -> Result<()> {
        let url = self.bucket.delete_object(Some(&self.credentials), key).sign(REQUEST_LIFETIME);
        checked(client().delete(url).send().map_err(http)?)?;
        Ok(())
    }

    pub fn delete_folder(&self, folder: &str) -> Result<()> {
        loop {
            let prefix = format!("{}/", folder.trim_end_matches('/'));
            let mut list = ListObjectsV2::new(&self.bucket, Some(&self.credentials));
            list.with_prefix(prefix);
            let response = checked(client().get(list.sign(REQUEST_LIFETIME)).send().map_err(http)?)?;
            let listed = ListObjectsV2::parse_response(&response.text().map_err(http)?).map_err(|e| io_error(e.to_string()))?;
            if listed.contents.is_empty() {
                return Ok(());
            }
            let objects: Vec<ObjectIdentifier> = listed.contents.into_iter().map(|object| ObjectIdentifier::new(object.key)).collect();
            let action = DeleteObjects::new(&self.bucket, Some(&self.credentials), objects.iter());
            let url = action.sign(REQUEST_LIFETIME);
            let (body, md5) = action.body_with_md5();
            checked(client().post(url).header("content-md5", md5).body(body).send().map_err(http)?)?;
        }
    }

    pub fn link(&self, key: &str, mime: &str, for_at_least: Duration) -> String {
        if let Some(cdn) = &self.cdn {
            return cdn.link(key, unix_now() + for_at_least.as_secs());
        }
        let mut action = self.bucket.get_object(Some(&self.credentials), key);
        action.query_mut().insert("response-content-type", mime.to_string());
        action.sign(for_at_least.min(MAX_LINK_LIFETIME)).to_string()
    }

    /// A link that has browsers save the file, as `disposition` says to. Straight to S3 even with a
    /// CDN, as the CDN's cache ignores what a link asks to be sent back with the file.
    pub fn download_link(&self, key: &str, mime: &str, disposition: &str, for_at_least: Duration) -> String {
        let mut action = self.bucket.get_object(Some(&self.credentials), key);
        action.query_mut().insert("response-content-type", mime.to_string());
        action.query_mut().insert("response-content-disposition", disposition.to_string());
        action.sign(for_at_least.min(MAX_LINK_LIFETIME)).to_string()
    }

    /// Links to everything in a folder, cheaply where that's possible.
    pub fn folder_links(&self, folder: &str, mime: &str, for_at_least: Duration) -> Box<dyn Fn(&str) -> String + '_> {
        if let Some(cdn) = &self.cdn {
            let query = cdn.folder_query(folder, unix_now() + for_at_least.as_secs());
            let base = format!("{}/{}", cdn.url, folder.trim_end_matches('/'));
            return Box::new(move |name| format!("{base}/{name}?{query}"));
        }
        let (folder, mime) = (folder.trim_end_matches('/').to_string(), mime.to_string());
        Box::new(move |name| self.link(&format!("{folder}/{name}"), &mime, for_at_least))
    }

    pub fn head_link(&self, key: &str, mime: &str, for_at_least: Duration) -> String {
        // A CloudFront link is good for HEAD too.
        if let Some(cdn) = &self.cdn {
            return cdn.link(key, unix_now() + for_at_least.as_secs());
        }
        let mut action = self.bucket.head_object(Some(&self.credentials), key);
        action.query_mut().insert("response-content-type", mime.to_string());
        action.sign(for_at_least.min(MAX_LINK_LIFETIME)).to_string()
    }

    /// Starts sending a file in parts, returning what identifies that.
    pub fn start_parts(&self, key: &str, mime: Option<&str>) -> Result<String> {
        let action = CreateMultipartUpload::new(&self.bucket, Some(&self.credentials), key);
        let mut request = client().post(action.sign(REQUEST_LIFETIME));
        if let Some(mime) = mime {
            request = request.header("content-type", mime);
        }
        let response = checked(request.send().map_err(http)?)?;
        let parsed = CreateMultipartUpload::parse_response(&response.text().map_err(http)?).map_err(|e| io_error(e.to_string()))?;
        Ok(parsed.upload_id().to_string())
    }

    /// Where to send a part. Needs no login, so clients can use it directly.
    pub fn part_url(&self, key: &str, id: &str, number: u64, lifetime: Duration) -> String {
        self.bucket.upload_part(Some(&self.credentials), key, number as u16, id).sign(lifetime).to_string()
    }

    /// The parts received so far.
    pub fn parts(&self, key: &str, id: &str) -> Result<Vec<StoredPart>> {
        let mut parts = Vec::new();
        let mut marker = None;
        loop {
            let mut action = ListParts::new(&self.bucket, Some(&self.credentials), key, id);
            if let Some(marker) = marker {
                action.set_part_number_marker(marker);
            }
            let response = checked(client().get(action.sign(REQUEST_LIFETIME)).send().map_err(http)?)?;
            let listed = ListParts::parse_response(&response.text().map_err(http)?).map_err(|e| io_error(e.to_string()))?;
            parts.extend(listed.parts.into_iter().map(|part| StoredPart { number: part.number.into(), etag: part.etag, size: part.size }));
            match listed.next_part_number_marker {
                Some(next) if marker != Some(next) && next != 0 && parts.len() % 1000 == 0 => marker = Some(next),
                _ => return Ok(parts),
            }
        }
    }

    /// Turns the parts into the file. `etags` are in order, starting from part 1.
    pub fn finish_parts(&self, key: &str, id: &str, etags: &[String]) -> Result<()> {
        let action = CompleteMultipartUpload::new(&self.bucket, Some(&self.credentials), key, id, etags.iter().map(String::as_str));
        let url = action.sign(REQUEST_LIFETIME);
        checked(client().post(url).body(action.body()).send().map_err(http)?)?;
        Ok(())
    }

    pub fn abort_parts(&self, key: &str, id: &str) -> Result<()> {
        let url = self.bucket.abort_multipart_upload(Some(&self.credentials), key, id).sign(REQUEST_LIFETIME);
        checked(client().delete(url).send().map_err(http)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rsa::{pkcs1v15::{Signature, VerifyingKey}, pkcs8::EncodePrivateKey as _, signature::Verifier as _};

    /// Base64 as CloudFront has it, back to bytes.
    fn decoded(text: &str) -> Vec<u8> {
        STANDARD.decode(text.replace('-', "+").replace('_', "=").replace('~', "/")).unwrap()
    }

    fn query<'a>(link: &'a str, name: &str) -> &'a str {
        let query = link.split_once('?').unwrap().1;
        query.split('&').find_map(|pair| pair.strip_prefix(&format!("{name}=")[..])).unwrap_or_else(|| panic!("no {name} in {link}"))
    }

    fn store(key: &RsaPrivateKey) -> S3Store {
        let cdn = CdnConfig {
            url: "https://cdn.example/".into(),
            key_id: "KEY123".into(),
            private_key: key.to_pkcs8_pem(Default::default()).unwrap().to_string(),
        };
        S3Store::new(&S3Config {
            bucket: "b".into(),
            region: "us-east-1".into(),
            endpoint: None,
            access_key: Some("a".into()),
            secret_key: Some("s".into()),
            session_token: None,
            cdn: Some(cdn),
            path_style: None,
        })
        .unwrap()
    }

    fn checks_out(key: &RsaPrivateKey, signed: &str, signature: &str) -> bool {
        let verifier = VerifyingKey::<Sha1>::new(key.to_public_key());
        let signature = Signature::try_from(decoded(signature).as_slice()).unwrap();
        verifier.verify(signed.as_bytes(), &signature).is_ok()
    }

    #[test]
    fn containers_say_where_their_credentials_are() {
        let vars = |set: &'static [(&str, &str)]| move |name: &str| set.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string());
        assert_eq!(container_credentials_url(vars(&[("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI", "/v2/x")])).as_deref(), Some("http://169.254.170.2/v2/x"));
        assert_eq!(container_credentials_url(vars(&[("AWS_CONTAINER_CREDENTIALS_FULL_URI", "http://127.0.0.1:1/c")])).as_deref(), Some("http://127.0.0.1:1/c"));
        assert_eq!(container_credentials_url(vars(&[("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI", "")])), None);
    }

    #[test]
    fn container_credentials_are_kept_then_refreshed() {
        use std::{io::{BufRead as _, BufReader}, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        // Answers twice, then stops answering.
        let server = std::thread::spawn(move || {
            for n in 1..=2 {
                let (mut stream, _) = listener.accept().unwrap();
                BufReader::new(&stream).lines().take_while(|line| line.as_ref().is_ok_and(|l| !l.is_empty())).for_each(drop);
                let body = format!(r#"{{"AccessKeyId":"key{n}","SecretAccessKey":"s","Token":"t","Expiration":"2030-01-01T00:00:00Z"}}"#);
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let (kept, long) = (Refreshed::default(), Duration::from_secs(60));
        assert_eq!(kept.get(&url, long).unwrap().key(), "key1");
        assert_eq!(kept.get(&url, long).unwrap().key(), "key1");
        assert_eq!(kept.get(&url, Duration::ZERO).unwrap().key(), "key2");
        server.join().unwrap();
        assert_eq!(kept.get(&url, Duration::ZERO).unwrap().key(), "key2", "old ones are better than none");
        assert!(Refreshed::default().get(&url, long).is_err());
    }

    #[test]
    fn links_are_signed_as_cloudfront_wants() {
        let key = RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
        let store = store(&key);
        let link = store.link("videos/a.mp4", "video/mp4", Duration::from_secs(100));
        assert!(link.starts_with("https://cdn.example/videos/a.mp4?Expires="), "{link}");
        assert_eq!(query(&link, "Key-Pair-Id"), "KEY123");
        let expires = query(&link, "Expires");
        assert!(expires.parse::<u64>().unwrap() >= unix_now() + 99);
        // Exactly this, with no spaces: CloudFront rebuilds it from the link to check the signature.
        let policy = format!(r#"{{"Statement":[{{"Resource":"https://cdn.example/videos/a.mp4","Condition":{{"DateLessThan":{{"AWS:EpochTime":{expires}}}}}}}]}}"#);
        assert!(checks_out(&key, &policy, query(&link, "Signature")));
        assert!(!checks_out(&key, &policy.replace("a.mp4", "b.mp4"), query(&link, "Signature")));
        assert_eq!(store.head_link("videos/a.mp4", "video/mp4", Duration::from_secs(100)).split_once('?').unwrap().0, link.split_once('?').unwrap().0);
    }

    #[test]
    fn downloads_go_around_the_cdn_to_be_named() {
        let key = RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
        let link = store(&key).download_link("videos/a.mp4", "video/mp4", "attachment; filename=\"A clip.mp4\"", Duration::from_secs(100));
        assert!(link.starts_with("https://b.s3.us-east-1.amazonaws.com/videos/a.mp4?"), "{link}");
        assert_eq!(query(&link, "response-content-disposition"), "attachment%3B%20filename%3D%22A%20clip.mp4%22");
        assert!(link.contains("X-Amz-Signature="), "{link}");
    }

    #[test]
    fn a_folder_is_signed_once_and_covers_only_itself() {
        let key = RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap();
        let store = store(&key);
        let links = store.folder_links("cache/hls/a/", "video/mp2t", Duration::from_secs(100));
        let (first, second) = (links("720/0.ts"), links("720/1.ts"));
        assert!(first.starts_with("https://cdn.example/cache/hls/a/720/0.ts?Policy="), "{first}");
        assert_eq!(first.split_once('?').unwrap().1, second.split_once('?').unwrap().1);

        let policy = String::from_utf8(decoded(query(&first, "Policy"))).unwrap();
        assert!(policy.contains(r#""Resource":"https://cdn.example/cache/hls/a/*""#), "{policy}");
        assert!(!policy.contains(' '), "{policy}");
        assert!(checks_out(&key, &policy, query(&first, "Signature")));
    }
}
