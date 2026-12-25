//! Talking to Jellyfin.
//!
//! Made to keep working with newer servers:
//! - only addresses from Jellyfin's published API description (`/api-docs/openapi.json`), none it
//!   marks as deprecated; where one has moved before, the older address follows as a second try;
//! - signing in with the standard `Authorization` header only, never a key inside an address;
//! - answers are read tolerantly (see model.rs), and what Rollback saves back (your settings, an
//!   item's details) is the server's own answer with one field changed, so fields it doesn't know
//!   survive;
//! - `rollback --check-server` runs every call here against a real server, and
//!   `.github/workflows/desktop.yml` does that weekly with the newest Jellyfin.
//!
//! Every call blocks: they run on the worker threads of store.rs, never on the window's.

use crate::model::{Item, Json, Kind, Stream, read_streams, ticks};
use serde_json::{Value, json};
use std::{io::Read, sync::Arc, time::Duration};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    Unreachable,
    SignedOut,
    NotAllowed,
    /// The server answered, but not with what was asked (HTTP status).
    Status(u16),
    Other(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Unreachable => write!(f, "Can't reach your Jellyfin server. Check that it's on."),
            Error::SignedOut => write!(f, "Your sign-in has expired. Sign in again."),
            Error::NotAllowed => write!(f, "Your account isn't allowed to do that on this server."),
            Error::Status(404) => write!(f, "Your Jellyfin server doesn't have this."),
            Error::Status(s) => write!(f, "Jellyfin answered with an error ({s})."),
            Error::Other(s) => write!(f, "{s}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Percent-encodes one value for an address.
pub fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// "nas:8096" → "http://nas:8096". Plain addresses without a port get Jellyfin's usual one.
pub fn tidy_address(text: &str) -> String {
    let t = text.trim().trim_end_matches('/');
    let t = t.strip_suffix("/web/index.html").or(t.strip_suffix("/web")).unwrap_or(t);
    if t.is_empty() || t.contains("://") {
        return t.to_owned();
    }
    let (host, path) = t.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((t, String::new()));
    let has_port = host.rsplit_once(':').is_some_and(|(h, p)| p.chars().all(|c| c.is_ascii_digit()) && !h.ends_with(':'));
    if has_port { format!("http://{host}{path}") } else { format!("http://{host}:8096{path}") }
}

#[derive(Clone)]
pub struct Api {
    pub server: String,
    pub token: Option<String>,
    pub user_id: String,
    pub device_id: String,
    pub device_name: String,
    agent: Arc<ureq::Agent>,
}

pub struct SignedIn {
    pub token: String,
    pub user_id: String,
    pub user_name: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Sort {
    #[default]
    Title,
    Year,
    Added,
    Rating,
    Played,
    Runtime,
}

impl Sort {
    pub const ALL: [Sort; 6] = [Sort::Title, Sort::Year, Sort::Added, Sort::Rating, Sort::Played, Sort::Runtime];
    pub fn label(self) -> &'static str {
        match self {
            Sort::Title => "By Title",
            Sort::Year => "By Year",
            Sort::Added => "By Date Added",
            Sort::Rating => "By Rating",
            Sort::Played => "By Last Played",
            Sort::Runtime => "By Length",
        }
    }
    fn query(self) -> (&'static str, bool) {
        match self {
            Sort::Title => ("SortName", false),
            Sort::Year => ("ProductionYear,PremiereDate,SortName", true),
            Sort::Added => ("DateCreated,SortName", true),
            Sort::Rating => ("CommunityRating,SortName", true),
            Sort::Played => ("DatePlayed,SortName", true),
            Sort::Runtime => ("Runtime,SortName", true),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Filter {
    #[default]
    All,
    Unwatched,
    InProgress,
    Favorites,
    FourK,
    Genre(String),
}

impl Filter {
    pub fn label(&self) -> &str {
        match self {
            Filter::All => "All",
            Filter::Unwatched => "Unwatched",
            Filter::InProgress => "In Progress",
            Filter::Favorites => "Favorites",
            Filter::FourK => "4K",
            Filter::Genre(g) => g,
        }
    }
}

/// How a library is shown.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct Browse {
    pub parent: String,
    pub collection: String,
    pub sort: Sort,
    pub reversed: bool,
    pub filter: Filter,
}

pub const PAGE: usize = 100;

/// Everything a page can ask for. Also the key its answer is kept under.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Query {
    Me,
    ServerInfo,
    Views,
    Library(Browse, usize),
    /// The best rated title of a library: its picture in the sidebar.
    Cover(String),
    Genres(String),
    Item(String),
    Seasons(String),
    Episodes(String, String),
    Tracks(String),
    CollectionItems(String),
    /// What the server finds alike.
    Similar(String),
    Person(String),
    Search(String),
    People(String),
    Resume,
    NextUp,
    Latest(String),
    Sessions,
    Tasks,
}

/// An answer: the entries, how many there are in all, and what the server literally said.
#[derive(Clone, Debug, Default)]
pub struct Answer {
    pub items: Vec<Item>,
    pub total: usize,
    pub raw: Value,
}

const CARD: &str = "ChildCount,RecursiveItemCount";
const FULL: &str = "Overview,MediaStreams,ChildCount,RecursiveItemCount";

pub fn types_in(collection: &str) -> &'static str {
    match collection {
        "movies" => "Movie",
        "tvshows" => "Series",
        "music" => "MusicAlbum",
        "boxsets" => "BoxSet",
        "homevideos" | "musicvideos" => "Video,MusicVideo,Movie",
        _ => "Movie,Series,Video,MusicAlbum",
    }
}

/// What to play and everything known about it, ready before the player opens.
#[derive(Clone, Debug, Default)]
pub struct Playable {
    pub url: String,
    pub server_version: bool,
    pub session: String,
    pub source_id: String,
    pub streams: Vec<Stream>,
    pub audio: Option<i64>,
    pub subtitle: Option<i64>,
    /// Subtitles that come as files of their own: the streams' numbers, and address, title, language.
    pub added: Vec<i64>,
    pub external_subtitles: Vec<(String, String, String)>, // address, title, language
    pub segments: Vec<(String, f64, f64)>,
}

impl Api {
    pub fn new(server: &str, device_id: &str) -> Api {
        let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            // Room for a NAS waking its drives; a sleeping one still gives an error, not a frozen page.
            .timeout_global(Some(Duration::from_secs(30)))
            .max_idle_connections_per_host(16)
            .user_agent(format!("Rollback/{VERSION}"))
            .tls_config(tls)
            .build();
        let name = std::env::var("COMPUTERNAME").or_else(|_| std::fs::read_to_string("/etc/hostname")).unwrap_or_default();
        let name: String = name.trim().chars().filter(|c| c.is_ascii() && *c != '"' && !c.is_ascii_control()).collect();
        Api {
            server: server.trim_end_matches('/').to_owned(),
            token: None,
            user_id: String::new(),
            device_id: device_id.to_owned(),
            device_name: if name.is_empty() { "PC".into() } else { name },
            agent: Arc::new(ureq::Agent::new_with_config(agent)),
        }
    }

    pub fn authorization(&self) -> String {
        let mut s = format!("MediaBrowser Client=\"Rollback\", Device=\"{}\", DeviceId=\"{}\", Version=\"{VERSION}\"", self.device_name, self.device_id);
        if let Some(t) = &self.token {
            s.push_str(&format!(", Token=\"{t}\""));
        }
        s
    }

    fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Vec<u8>> {
        let url = if path.starts_with("http") { path.to_owned() } else { format!("{}{path}", self.server) };
        let auth = self.authorization();
        // A kept-open connection the server has closed meanwhile fails once: one more try.
        // (Not for POST: sending something twice could do it twice.)
        let tries = if method == "GET" { 2 } else { 1 };
        let mut last = Error::Unreachable;
        for _ in 0..tries {
            let res = match (method, body) {
                ("GET", _) => self.agent.get(&url).header("Authorization", &auth).call(),
                ("DELETE", _) => self.agent.delete(&url).header("Authorization", &auth).call(),
                (_, Some(b)) => self.agent.post(&url).header("Authorization", &auth).send_json(b),
                _ => self.agent.post(&url).header("Authorization", &auth).send_empty(),
            };
            match res {
                Ok(mut r) => {
                    let status = r.status().as_u16();
                    return match status {
                        200..=299 => {
                            let mut out = vec![];
                            r.body_mut().as_reader().read_to_end(&mut out).map_err(|_| Error::Unreachable)?;
                            Ok(out)
                        }
                        401 => Err(Error::SignedOut),
                        403 => Err(Error::NotAllowed),
                        s => Err(Error::Status(s)),
                    };
                }
                Err(ureq::Error::BadUri(_)) => return Err(Error::Other("That address doesn't look right.".into())),
                Err(ureq::Error::Rustls(_) | ureq::Error::Tls(_)) => last = Error::Other("The server's security certificate isn't trusted by this PC.".into()),
                Err(_) => last = Error::Unreachable,
            }
        }
        Err(last)
    }

    fn call(&self, method: &str, paths: &[String], body: Option<&Value>) -> Result<Value> {
        let mut last = Error::Status(404);
        for p in paths {
            match self.send(method, p, body) {
                Ok(b) if b.is_empty() => return Ok(Value::Null),
                Ok(b) => return Ok(serde_json::from_slice(&b).unwrap_or(Value::Null)),
                // Moved or gone in this version: the next address.
                Err(e @ Error::Status(404 | 405 | 410 | 501)) => last = e,
                Err(e) => return Err(e),
            }
        }
        Err(last)
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        self.call("GET", &[path.to_owned()], None)
    }

    pub fn post(&self, path: &str, body: Option<Value>) -> Result<Value> {
        self.call("POST", &[path.to_owned()], body.as_ref())
    }

    pub fn bytes(&self, path: &str) -> Result<Vec<u8>> {
        self.send("GET", path, None)
    }

    /// The start of a file, however large it is.
    pub fn first_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let mut r = self.agent.get(url).header("Authorization", &self.authorization()).call().map_err(|_| Error::Unreachable)?;
        if !r.status().is_success() {
            return Err(Error::Status(r.status().as_u16()));
        }
        let mut b = vec![];
        r.body_mut().as_reader().take(64 << 10).read_to_end(&mut b).map_err(|_| Error::Unreachable)?;
        Ok(b)
    }

    pub fn stop_task(&self, id: &str) -> Result<Value> {
        self.call("DELETE", &[format!("/ScheduledTasks/Running/{id}")], None)
    }

    // ----- Signing in -----

    pub fn public_info(&self) -> Result<Value> {
        let v = self.get("/System/Info/Public")?;
        if v.s("Id").is_empty() { Err(Error::Other("No Jellyfin server answered at this address.".into())) } else { Ok(v) }
    }

    pub fn public_users(&self) -> Result<Value> {
        self.get("/Users/Public")
    }

    fn signed_in(v: Value) -> Result<SignedIn> {
        let user = v.get("User").cloned().unwrap_or_default();
        let s = SignedIn { token: v.s("AccessToken"), user_id: user.s("Id"), user_name: user.s("Name") };
        if s.token.is_empty() || s.user_id.is_empty() { Err(Error::Other("The server's sign-in answer was empty.".into())) } else { Ok(s) }
    }

    pub fn sign_in(&self, name: &str, password: &str) -> Result<SignedIn> {
        match self.post("/Users/AuthenticateByName", Some(json!({"Username": name, "Pw": password}))) {
            Err(Error::SignedOut) => Err(Error::Other("Wrong username or password.".into())),
            r => Self::signed_in(r?),
        }
    }

    /// (code to approve, secret to ask with)
    pub fn quick_connect_start(&self) -> Result<(String, String)> {
        match self.post("/QuickConnect/Initiate", None) {
            Err(Error::SignedOut) => Err(Error::Other("Quick Connect is switched off on this server.".into())),
            r => r.map(|v| (v.s("Code"), v.s("Secret"))),
        }
    }

    pub fn quick_connect_poll(&self, secret: &str) -> Result<Option<SignedIn>> {
        let v = self.get(&format!("/QuickConnect/Connect?secret={}", enc(secret)))?;
        if v.b("Authenticated") != Some(true) {
            return Ok(None);
        }
        Self::signed_in(self.post("/Users/AuthenticateWithQuickConnect", Some(json!({"Secret": secret})))?).map(Some)
    }

    // ----- Browsing -----

    /// The addresses for a query, best first.
    pub fn paths(&self, q: &Query) -> Vec<String> {
        let u = &self.user_id;
        let items = |rest: String| vec![format!("/Items?userId={u}&{rest}"), format!("/Users/{u}/Items?{rest}")];
        match q {
            Query::Me => vec!["/Users/Me".into(), format!("/Users/{u}")],
            Query::ServerInfo => vec!["/System/Info/Public".into()],
            Query::Views => vec![format!("/UserViews?userId={u}"), format!("/Users/{u}/Views")],
            Query::Library(b, page) => {
                let (sort, down) = b.sort.query();
                let order = if down != b.reversed { "Descending" } else { "Ascending" };
                let filter = match &b.filter {
                    Filter::All => String::new(),
                    Filter::Unwatched => "&isPlayed=false".into(),
                    Filter::InProgress => "&filters=IsResumable".into(),
                    Filter::Favorites => "&isFavorite=true".into(),
                    Filter::FourK => "&is4K=true".into(),
                    Filter::Genre(g) => format!("&genres={}", enc(g)),
                };
                items(format!(
                    "parentId={}&recursive=true&includeItemTypes={}&sortBy={sort}&sortOrder={order}&startIndex={}&limit={PAGE}&fields={CARD}&enableTotalRecordCount=true{filter}",
                    b.parent,
                    types_in(&b.collection),
                    page * PAGE
                ))
            }
            Query::Cover(p) => items(format!(
                "parentId={p}&recursive=true&includeItemTypes=Movie,Series,MusicAlbum,Video&sortBy=CommunityRating,SortName&sortOrder=Descending&limit=1&imageTypes=Primary"
            )),
            Query::Genres(p) => vec![format!("/Genres?userId={u}&parentId={p}&sortBy=SortName&enableTotalRecordCount=false")],
            Query::Item(id) => vec![format!("/Items/{id}?userId={u}"), format!("/Users/{u}/Items/{id}")],
            Query::Seasons(id) => vec![format!("/Shows/{id}/Seasons?userId={u}&fields={CARD}")],
            Query::Episodes(s, season) => vec![format!("/Shows/{s}/Episodes?userId={u}&seasonId={season}&fields={FULL}")],
            Query::Tracks(id) => items(format!("parentId={id}&includeItemTypes=Audio&recursive=true&sortBy=ParentIndexNumber,IndexNumber,SortName")),
            Query::CollectionItems(id) => items(format!("parentId={id}&sortBy=ProductionYear,SortName&fields={CARD}")),
            Query::Similar(id) => vec![format!("/Items/{id}/Similar?userId={u}&limit=16&fields={CARD}")],
            Query::Person(id) => {
                items(format!("personIds={id}&recursive=true&includeItemTypes=Movie,Series&sortBy=ProductionYear,SortName&sortOrder=Descending&fields={CARD}"))
            }
            Query::Search(t) => items(format!(
                "searchTerm={}&recursive=true&includeItemTypes=Movie,Series,Episode,MusicAlbum,BoxSet&limit=60&fields={CARD}&enableTotalRecordCount=false",
                enc(t)
            )),
            Query::People(t) => vec![format!("/Persons?searchTerm={}&limit=12&userId={u}", enc(t))],
            Query::Resume => vec![
                format!("/UserItems/Resume?userId={u}&limit=20&mediaTypes=Video&fields={FULL}"),
                format!("/Users/{u}/Items/Resume?limit=20&mediaTypes=Video&fields={FULL}"),
            ],
            Query::NextUp => vec![format!("/Shows/NextUp?userId={u}&limit=20&enableResumable=false&enableRewatching=false&fields={FULL}")],
            Query::Latest(view) => vec![
                format!("/Items/Latest?userId={u}&parentId={view}&limit=20&fields={CARD}"),
                format!("/Users/{u}/Items/Latest?parentId={view}&limit=20&fields={CARD}"),
            ],
            Query::Sessions => vec!["/Sessions?activeWithinSeconds=600".into()],
            Query::Tasks => vec!["/ScheduledTasks?isHidden=false".into()],
        }
    }

    pub fn ask(&self, q: &Query) -> Result<Answer> {
        Ok(Self::read(self.call("GET", &self.paths(q), None)?))
    }

    /// Reads an answer whatever its shape: a list, a page of a list, or a single entry.
    pub fn read(raw: Value) -> Answer {
        let list = raw.as_array().map(Vec::as_slice);
        let items: Vec<Item> = match list.or(raw.get("Items").and_then(Value::as_array).map(Vec::as_slice)) {
            Some(l) => l.iter().map(Item::read).collect(),
            None => vec![Item::read(&raw)],
        };
        let total = raw.i("TotalRecordCount").map(|t| t.max(0) as usize).unwrap_or(0).max(items.len());
        Answer { items, total, raw }
    }

    /// Everything a press on Play means for `item`: a film is itself, an episode goes on into the
    /// ones after it, a show starts at its next episode. Returns the queue and where to start.
    pub fn queue_for(&self, item: &Item, shuffle: bool) -> Result<(Vec<Item>, usize)> {
        let u = &self.user_id;
        let list = |q: Query| self.ask(&q).map(|a| a.items);
        let episodes = |series: &str, more: &str| {
            self.call("GET", &[format!("/Shows/{series}/Episodes?userId={u}&fields={FULL}{more}")], None).map(|v| Self::read(v).items)
        };
        let mut items = match item.kind {
            Kind::Episode if !item.series_id.is_empty() => {
                let from = episodes(&item.series_id, &format!("&startItemId={}&limit=100", item.id)).unwrap_or_default();
                if from.first().is_some_and(|f| f.id == item.id) { from } else { vec![item.clone()] }
            }
            Kind::Series if shuffle => episodes(&item.id, "&sortBy=Random&limit=200")?,
            Kind::Series => {
                let next = self.call("GET", &[format!("/Shows/NextUp?userId={u}&seriesId={}&fields={FULL}", item.id)], None);
                match next.map(|v| Self::read(v).items).unwrap_or_default().first() {
                    Some(n) => return self.queue_for(n, false),
                    None => episodes(&item.id, "&limit=300")?,
                }
            }
            Kind::Season => {
                let all = list(Query::Episodes(item.series_id.clone(), item.id.clone()))?;
                let at = all.iter().position(|e| !e.played).unwrap_or(0);
                if !shuffle && !all.is_empty() {
                    return Ok((all, at));
                }
                all
            }
            Kind::Album => list(Query::Tracks(item.id.clone()))?,
            Kind::BoxSet => list(Query::CollectionItems(item.id.clone()))?,
            _ => vec![item.clone()],
        };
        if shuffle {
            shuffle_items(&mut items);
        }
        let flat = self.flatten(items);
        if flat.is_empty() { Err(Error::Other("There's nothing to play here.".into())) } else { Ok((flat, 0)) }
    }

    /// Whole shows, seasons and albums in a list play in full, in place.
    pub fn flatten(&self, items: Vec<Item>) -> Vec<Item> {
        let mut flat = vec![];
        for i in items {
            match i.kind {
                Kind::Series => {
                    let path = format!("/Shows/{}/Episodes?userId={}&fields={FULL}&limit=300", i.id, self.user_id);
                    flat.extend(self.get(&path).map(|v| Self::read(v).items).unwrap_or_default());
                }
                Kind::Season | Kind::Album => flat.extend(self.queue_for(&i, false).map(|q| q.0).unwrap_or_default()),
                _ => flat.push(i),
            }
            if flat.len() > 1000 {
                break; // days of video already
            }
        }
        flat.retain(Item::is_playable);
        flat
    }

    /// A library, played from the top or shuffled.
    pub fn library_queue(&self, b: &Browse, shuffle: bool) -> Result<Vec<Item>> {
        let mut path = self.paths(&Query::Library(b.clone(), 0));
        if shuffle {
            let sort = format!("sortBy={}", b.sort.query().0);
            for p in &mut path {
                *p = p.replace(&sort, "sortBy=Random");
            }
        }
        Ok(Self::read(self.call("GET", &path, None)?).items)
    }

    // ----- Changing things -----

    pub fn set_played(&self, id: &str, on: bool) -> Result<Value> {
        let u = &self.user_id;
        self.call(if on { "POST" } else { "DELETE" }, &[format!("/UserPlayedItems/{id}?userId={u}"), format!("/Users/{u}/PlayedItems/{id}")], None)
    }

    pub fn set_favorite(&self, id: &str, on: bool) -> Result<Value> {
        let u = &self.user_id;
        self.call(if on { "POST" } else { "DELETE" }, &[format!("/UserFavoriteItems/{id}?userId={u}"), format!("/Users/{u}/FavoriteItems/{id}")], None)
    }

    /// My own stars, 0 to 10.
    pub fn set_rating(&self, id: &str, rating: f64) -> Result<Value> {
        let u = &self.user_id;
        let body = json!({"Rating": rating});
        self.call("POST", &[format!("/UserItems/{id}/UserData?userId={u}"), format!("/Users/{u}/Items/{id}/UserData")], Some(&body))
    }

    /// Changes an item's details: the server's full answer with `fields` replaced, sent back.
    pub fn edit_item(&self, id: &str, fields: Vec<(&str, Value)>) -> Result<Value> {
        let mut v = self.call("GET", &self.paths(&Query::Item(id.into())), None)?;
        for (k, x) in fields {
            v[k] = x;
        }
        self.post(&format!("/Items/{id}"), Some(v))
    }

    /// Changes one of my settings on the server, leaving every other one as it is.
    pub fn set_preference(&self, key: &str, value: Value) -> Result<Value> {
        let me = self.call("GET", &self.paths(&Query::Me), None)?;
        let mut c = me.get("Configuration").cloned().ok_or(Error::Status(404))?;
        c[key] = value;
        let u = &self.user_id;
        self.call("POST", &[format!("/Users/Configuration?userId={u}"), format!("/Users/{u}/Configuration")], Some(&c))
    }

    // ----- Playing -----

    /// Asks the server how to play `item`. The original file needs no permission from a device
    /// profile (mpv plays everything); the server's version is asked for with one.
    pub fn playable(&self, item: &Item, server_version: bool, audio: Option<i64>, subtitle: Option<i64>) -> Result<Playable> {
        const MAX: i64 = 120_000_000;
        let formats = |list: &[&str], how: &str| list.iter().map(|f| json!({"Format": f, "Method": how})).collect::<Vec<_>>();
        let mut subs = formats(&["srt", "subrip", "ass", "ssa", "vtt", "webvtt"], "External");
        subs.extend(formats(&["pgssub", "pgs", "dvdsub", "dvbsub", "vobsub"], if server_version { "Encode" } else { "Embed" }));
        let sdr = |codec: &str| {
            json!({"Type": "Video", "Codec": codec, "Conditions": [
                {"Condition": "EqualsAny", "Property": "VideoRangeType", "Value": "SDR", "IsRequired": false}]})
        };
        let profile = json!({
            "Name": "Rollback", "MaxStreamingBitrate": MAX, "MaxStaticBitrate": MAX,
            "DirectPlayProfiles": if server_version { json!([]) } else { json!([{"Type": "Video"}, {"Type": "Audio"}]) },
            "TranscodingProfiles": [
                // (Not mp4 parts: jumping through those breaks the picture.)
                {"Container": "ts", "Type": "Video", "VideoCodec": "h264", "AudioCodec": "eac3,ac3,aac", "Protocol": "hls",
                 "Context": "Streaming", "MaxAudioChannels": "6", "MinSegments": 1, "BreakOnNonKeyFrames": true},
                {"Container": "mp3", "Type": "Audio", "AudioCodec": "mp3", "Protocol": "http", "Context": "Streaming"}],
            "CodecProfiles": [sdr("hevc"), sdr("h264")], "SubtitleProfiles": subs, "ContainerProfiles": [],
        });
        let mut body = json!({
            "UserId": self.user_id, "DeviceProfile": profile, "MaxStreamingBitrate": MAX, "AutoOpenLiveStream": true,
            "EnableDirectPlay": !server_version, "EnableDirectStream": !server_version, "EnableTranscoding": server_version,
            "AllowVideoStreamCopy": false, "AllowAudioStreamCopy": true,
        });
        if let Some(a) = audio {
            body["AudioStreamIndex"] = a.into();
        }
        if let Some(s) = subtitle {
            body["SubtitleStreamIndex"] = s.into();
        }
        let v = self.post(&format!("/Items/{}/PlaybackInfo?userId={}", item.id, self.user_id), Some(body))?;
        let Some(source) = v.list("MediaSources").first() else {
            return Err(Error::Other("The server has no file for this title.".into()));
        };
        let source_id = Some(source.s("Id")).filter(|s| !s.is_empty()).unwrap_or_else(|| item.id.clone());
        let full = |p: &str| if p.starts_with("http") { p.to_owned() } else { format!("{}{p}", self.server) };
        let session = v.s("PlaySessionId");
        let url = if server_version {
            let t = source.s("TranscodingUrl");
            if t.is_empty() {
                return Err(Error::Other("The server didn't offer a converted version of this title.".into()));
            }
            full(&t)
        } else {
            let what = if item.kind == Kind::Audio { "Audio" } else { "Videos" };
            format!("{}/{what}/{}/stream?static=true&mediaSourceId={source_id}&playSessionId={session}&deviceId={}", self.server, item.id, enc(&self.device_id))
        };
        let streams = read_streams(source);
        let beside: Vec<&Stream> =
            streams.iter().filter(|s| s.kind == "Subtitle" && if server_version { !s.delivery_url.is_empty() } else { s.external }).collect();
        let added = beside.iter().map(|s| s.index).collect();
        let external_subtitles = beside
            .iter()
            .map(|s| {
                let address = if s.delivery_url.is_empty() {
                    let ext = if s.codec == "subrip" { "srt" } else { &s.codec };
                    format!("{}/Videos/{}/{source_id}/Subtitles/{}/0/Stream.{ext}", self.server, item.id, s.index)
                } else {
                    full(&s.delivery_url)
                };
                (address, s.display.clone(), s.language.clone())
            })
            .collect();
        Ok(Playable {
            url,
            server_version,
            session,
            source_id,
            audio: audio.or(source.i("DefaultAudioStreamIndex")),
            subtitle: subtitle.or(source.i("DefaultSubtitleStreamIndex")).filter(|s| *s >= 0),
            streams,
            added,
            external_subtitles,
            segments: if item.kind == Kind::Audio { vec![] } else { self.segments(&item.id) },
        })
    }

    /// Where the intro, recap and credits are, when the server knows.
    fn segments(&self, id: &str) -> Vec<(String, f64, f64)> {
        let v = self.get(&format!("/MediaSegments/{id}")).unwrap_or_default();
        let at = |s: &Value, k: &str| s.f(k).unwrap_or(0.0) / 1e7;
        v.list("Items").iter().map(|s| (s.s("Type"), at(s, "StartTicks"), at(s, "EndTicks"))).filter(|s| s.2 > s.1).collect()
    }

    /// Tells the server where playback is. `what`: "", "/Progress" or "/Stopped".
    pub fn report(&self, what: &str, item: &str, p: &Playable, position: f64, paused: bool, audio: Option<i64>, subtitle: Option<i64>) -> Result<Value> {
        let mut b = json!({
            "ItemId": item, "MediaSourceId": p.source_id, "PlaySessionId": p.session, "PositionTicks": ticks(position),
            "IsPaused": paused, "CanSeek": true, "PlayMethod": if p.server_version { "Transcode" } else { "DirectPlay" },
            "SubtitleStreamIndex": subtitle.unwrap_or(-1),
        });
        if let Some(a) = audio {
            b["AudioStreamIndex"] = a.into();
        }
        self.post(&format!("/Sessions/Playing{what}"), Some(b))
    }

    pub fn sign_out(&self) {
        let _ = self.post("/Sessions/Logout", None);
    }
}

pub fn shuffle_items<T>(v: &mut [T]) {
    use std::hash::{BuildHasher, Hasher, RandomState};
    let mut seed = RandomState::new().build_hasher().finish() | 1;
    for i in (1..v.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        v.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

/// Jellyfin servers that answer on the home network: (name, address).
pub fn discover() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = vec![];
    let Ok(s) = std::net::UdpSocket::bind("0.0.0.0:0") else { return found };
    let _ = s.set_broadcast(true);
    let _ = s.set_read_timeout(Some(Duration::from_millis(700)));
    let _ = s.send_to(b"Who is JellyfinServer?", "255.255.255.255:7359");
    let mut buf = [0u8; 4096];
    while let Ok((n, _)) = s.recv_from(&mut buf) {
        let v: Value = serde_json::from_slice(&buf[..n]).unwrap_or_default();
        let a = v.s("Address");
        if !a.is_empty() && !found.iter().any(|f| f.1 == a) {
            found.push((v.s("Name"), a));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        for (typed, want) in [
            ("nas", "http://nas:8096"),
            (" 10.0.0.5:8096/ ", "http://10.0.0.5:8096"),
            ("https://tv.example.com/", "https://tv.example.com"),
            ("https://example.com/jellyfin/web/index.html", "https://example.com/jellyfin"),
            ("nas/jellyfin", "http://nas:8096/jellyfin"),
            ("", ""),
        ] {
            assert_eq!(tidy_address(typed), want, "{typed}");
        }
    }

    /// The client has no playlists: a search must not bring them back in.
    #[test]
    fn search_leaves_playlists_out() {
        let paths = Api::new("http://nas:8096", "test").paths(&Query::Search("alien".into()));
        assert!(!paths.is_empty() && paths.iter().all(|p| p.contains("BoxSet") && !p.contains("Playlist")), "{paths:?}");
    }

    #[test]
    fn answers_of_any_shape() {
        assert_eq!(Api::read(json!([{"Id": "1"}, {"Id": "2"}])).items.len(), 2);
        let page = Api::read(json!({"Items": [{"Id": "1"}], "TotalRecordCount": 300}));
        assert_eq!((page.items.len(), page.total), (1, 300));
        assert_eq!(Api::read(json!({"Id": "x", "Name": "One"})).items[0].name, "One");
        // A count that disappears one day leaves what there is.
        assert_eq!(Api::read(json!({"Items": [{"Id": "1"}]})).total, 1);
    }

    #[test]
    fn the_key_is_only_in_the_header() {
        let mut a = Api::new("http://x", "dev");
        a.token = Some("sekret".into());
        a.user_id = "me".into();
        assert!(a.authorization().contains("Token=\"sekret\""));
        for q in [Query::Views, Query::Item("1".into()), Query::Search("a b&c".into()), Query::Library(Browse::default(), 2)] {
            assert!(a.paths(&q).iter().all(|p| !p.contains("sekret") && !p.contains(' ')));
        }
        assert!(a.paths(&Query::Search("a b&c".into()))[0].contains("searchTerm=a%20b%26c"));
    }

    /// A server that gives every question the same answer.
    fn server_saying(answer: &'static str) -> Api {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let api = Api::new(&format!("http://{}", l.local_addr().unwrap()), "test");
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let _ = c.read(&mut [0; 8192]);
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close";
                let _ = write!(c, "{head}\r\nContent-Length: {}\r\n\r\n{answer}", answer.len());
            }
        });
        api
    }

    #[test]
    fn an_empty_season_has_nothing_to_play() {
        let season = Item { kind: Kind::Season, id: "s1".into(), series_id: "show".into(), ..Default::default() };
        let empty = server_saying(r#"{"Items":[],"TotalRecordCount":0}"#);
        for shuffle in [false, true] {
            let r = empty.queue_for(&season, shuffle);
            assert_eq!(r.map(|q| q.0.len()).map_err(|e| e.to_string()), Err("There's nothing to play here.".to_owned()));
        }
        // One with episodes starts at the first that wasn't watched.
        let two = server_saying(r#"{"Items":[{"Id":"a","Type":"Episode","UserData":{"Played":true}},{"Id":"b","Type":"Episode"}]}"#);
        let (q, at) = two.queue_for(&season, false).ok().unwrap();
        assert_eq!((q.len(), at), (2, 1));
    }

    #[test]
    fn shuffling_keeps_everything() {
        let mut v: Vec<_> = (0..100).collect();
        shuffle_items(&mut v);
        assert_ne!(v, (0..100).collect::<Vec<_>>());
        v.sort();
        assert_eq!(v, (0..100).collect::<Vec<_>>());
    }
}
