//! What Jellyfin sends, read tolerantly.
//!
//! Nothing here can fail: a field that is missing, renamed or has another type in some future
//! Jellyfin simply reads as empty, and fields Rollback doesn't know are ignored. One changed field
//! never takes a whole page down.

use serde_json::Value;

/// Reads fields out of JSON without ever failing.
pub trait Json {
    fn s(&self, key: &str) -> String;
    fn i(&self, key: &str) -> Option<i64>;
    fn f(&self, key: &str) -> Option<f64>;
    fn b(&self, key: &str) -> Option<bool>;
    fn list(&self, key: &str) -> &[Value];
}

impl Json for Value {
    fn s(&self, key: &str) -> String {
        match self.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    }
    fn i(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
            Value::String(s) => s.parse().ok(),
            _ => None,
        }
    }
    fn f(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        }
    }
    fn b(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            Value::Bool(b) => Some(*b),
            Value::String(s) => s.to_ascii_lowercase().parse().ok(),
            _ => None,
        }
    }
    fn list(&self, key: &str) -> &[Value] {
        self.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum Kind {
    Movie,
    Series,
    Season,
    Episode,
    BoxSet,
    Album,
    Artist,
    Audio,
    Person,
    /// Anything Rollback has no page for (yet). Shown as a plain card.
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    pub index: i64,
    pub kind: String, // Video, Audio, Subtitle
    pub codec: String,
    pub language: String,
    pub title: String,
    pub display: String,
    pub channels: i64,
    pub height: i64,
    pub width: i64,
    pub range: String, // VideoRangeType: SDR, HDR10, DOVI…
    pub external: bool,
    pub default: bool,
    pub delivery_url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub role: String,
    pub kind: String,
    pub image: Option<String>,
}

/// A film, show, episode, library… one entry of the server's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub original_name: String,
    pub kind: Kind,
    pub collection: String,
    pub year: Option<i64>,
    pub end_year: Option<i64>,
    pub continuing: bool,
    pub runtime: f64, // seconds
    pub overview: String,
    pub genres: Vec<String>,
    pub studios: Vec<String>,
    pub people: Vec<Person>,
    pub children: Option<i64>,
    pub episodes: Option<i64>,
    pub index: Option<i64>,
    pub parent_index: Option<i64>,
    pub series_id: String,
    pub series_name: String,
    pub season_id: String,
    pub season_name: String,
    pub album: String,
    pub album_id: String,
    pub artist: String,
    pub primary: Option<String>, // the picture's version
    pub thumb: Option<String>,
    pub backdrop: Option<(String, String)>, // (item, version)
    pub series_primary: Option<String>,
    pub album_primary: Option<String>,
    pub played: bool,
    pub favorite: bool,
    pub position: f64, // seconds
    pub unplayed: i64,
    pub last_played: String,
    pub my_rating: Option<f64>, // 0–10
    pub community_rating: Option<f64>,
    /// For whom it is: "PG-13", "FSK-12"…
    #[cfg(feature = "bigpicture")]
    pub official: String,
    pub streams: Vec<Stream>,
    pub container: String,
    pub video_type: String,
}

const TICKS: f64 = 10_000_000.0;

pub fn ticks(seconds: f64) -> i64 {
    (seconds.max(0.0) * TICKS) as i64
}

fn tag(v: &Value, key: &str) -> Option<String> {
    Some(v.s(key)).filter(|s| !s.is_empty())
}

fn year_of(date: &str) -> Option<i64> {
    date.get(..4)?.parse().ok().filter(|y| *y > 1)
}

impl Item {
    pub fn read(v: &Value) -> Item {
        let null = Value::Null;
        let user = v.get("UserData").unwrap_or(&null);
        let images = v.get("ImageTags").unwrap_or(&null);
        let id = v.s("Id");
        let first = |key: &str| v.list(key).first().and_then(|t| t.as_str()).map(str::to_owned);
        let backdrop =
            first("BackdropImageTags").map(|t| (id.clone(), t)).or_else(|| Some((tag(v, "ParentBackdropItemId")?, first("ParentBackdropImageTags")?)));
        // Streams sit on the item; some answers only carry them inside the media source.
        let source = v.list("MediaSources").first().unwrap_or(&null);
        let streams = if v.list("MediaStreams").is_empty() { source } else { v };
        Item {
            kind: match v.s("Type").as_str() {
                "Movie" | "Video" | "MusicVideo" => Kind::Movie,
                "Series" => Kind::Series,
                "Season" => Kind::Season,
                "Episode" => Kind::Episode,
                "BoxSet" => Kind::BoxSet,
                "MusicAlbum" => Kind::Album,
                "MusicArtist" => Kind::Artist,
                "Audio" => Kind::Audio,
                "Person" => Kind::Person,
                _ => Kind::Other,
            },
            name: v.s("Name"),
            original_name: v.s("OriginalTitle"),
            collection: v.s("CollectionType"),
            year: v.i("ProductionYear"),
            end_year: year_of(&v.s("EndDate")),
            continuing: v.s("Status") == "Continuing",
            runtime: v.f("RunTimeTicks").unwrap_or(0.0) / TICKS,
            overview: plain_text(&v.s("Overview")),
            genres: v.list("Genres").iter().filter_map(|g| g.as_str().map(str::to_owned)).collect(),
            studios: v.list("Studios").iter().map(|s| s.s("Name")).collect(),
            people: v
                .list("People")
                .iter()
                .map(|p| Person { id: p.s("Id"), name: p.s("Name"), role: p.s("Role"), kind: p.s("Type"), image: tag(p, "PrimaryImageTag") })
                .collect(),
            children: v.i("ChildCount"),
            episodes: v.i("RecursiveItemCount"),
            index: v.i("IndexNumber"),
            parent_index: v.i("ParentIndexNumber"),
            series_id: v.s("SeriesId"),
            series_name: v.s("SeriesName"),
            season_id: v.s("SeasonId"),
            season_name: v.s("SeasonName"),
            album: v.s("Album"),
            album_id: v.s("AlbumId"),
            artist: Some(v.s("AlbumArtist"))
                .filter(|a| !a.is_empty())
                .unwrap_or_else(|| v.list("Artists").first().and_then(|a| a.as_str()).unwrap_or("").to_owned()),
            primary: tag(images, "Primary"),
            thumb: tag(images, "Thumb"),
            backdrop,
            series_primary: tag(v, "SeriesPrimaryImageTag"),
            album_primary: tag(v, "AlbumPrimaryImageTag"),
            played: user.b("Played").unwrap_or(false),
            favorite: user.b("IsFavorite").unwrap_or(false),
            position: user.f("PlaybackPositionTicks").unwrap_or(0.0) / TICKS,
            unplayed: user.i("UnplayedItemCount").unwrap_or(0),
            last_played: user.s("LastPlayedDate"),
            my_rating: user.f("Rating"),
            community_rating: v.f("CommunityRating"),
            #[cfg(feature = "bigpicture")]
            official: v.s("OfficialRating"),
            streams: read_streams(streams),
            container: v.s("Container"),
            video_type: v.s("VideoType"),
            id,
        }
    }

    pub fn is_playable(&self) -> bool {
        matches!(self.kind, Kind::Movie | Kind::Episode | Kind::Audio)
    }

    pub fn progress(&self) -> Option<f32> {
        (self.position > 0.0 && self.runtime > 0.0).then(|| (self.position / self.runtime).clamp(0.0, 1.0) as f32)
    }

    /// The grey line under a title: "2017", "5 seasons", "26 episodes".
    pub fn subtitle(&self) -> String {
        match self.kind {
            Kind::Series => match (self.children, self.episodes) {
                (Some(1), Some(n)) if n > 0 => count(n, "episode"),
                (Some(n), _) if n > 0 => count(n, "season"),
                (_, Some(n)) if n > 0 => count(n, "episode"),
                _ => self.years(),
            },
            Kind::Season => self.children.or(self.episodes).map(|n| count(n, "episode")).unwrap_or_default(),
            Kind::Episode => match (self.parent_index, self.index) {
                (Some(s), Some(e)) => format!("S{s} · E{e}"),
                (_, Some(e)) => format!("E{e}"),
                _ => String::new(),
            },
            Kind::Album | Kind::Audio => self.artist.clone(),
            Kind::BoxSet => self.children.map(|n| count(n, "item")).unwrap_or_default(),
            _ => self.year.map(|y| y.to_string()).unwrap_or_default(),
        }
    }

    /// "2000", "2005 - 2017", or "2019 - now" for a show still running.
    pub fn years(&self) -> String {
        match (self.year, self.end_year) {
            (Some(a), Some(b)) if self.kind == Kind::Series && b > a => format!("{a} - {b}"),
            (Some(a), None) if self.kind == Kind::Series && self.continuing => format!("{a} - now"),
            (Some(a), _) => a.to_string(),
            _ => String::new(),
        }
    }

    /// The stars: mine if I rated it, else what everyone thinks. Out of five.
    pub fn stars(&self) -> (f32, bool) {
        match (self.my_rating, self.community_rating) {
            (Some(r), _) => ((r / 2.0) as f32, true),
            (None, Some(r)) => ((r / 2.0) as f32, false),
            _ => (0.0, false),
        }
    }

    pub fn people_of(&self, kinds: &[&str]) -> String {
        let mut names: Vec<&str> = vec![];
        for p in &self.people {
            if kinds.contains(&p.kind.as_str()) && !names.contains(&p.name.as_str()) {
                names.push(&p.name);
            }
        }
        names.truncate(3);
        names.join(", ")
    }

    /// The people in the order they're shown: who directed it, then the cast. Each once.
    pub fn credits(&self) -> Vec<&Person> {
        let mut all: Vec<&Person> = vec![];
        let directors = self.people.iter().filter(|p| p.kind == "Director");
        for p in directors.chain(self.people.iter().filter(|p| p.kind != "Director")) {
            if !all.iter().any(|x| x.id == p.id && x.name == p.name) {
                all.push(p);
            }
        }
        all
    }

    /// "1080p (H.264)"
    pub fn video_line(&self) -> String {
        let Some(v) = self.streams.iter().find(|s| s.kind == "Video") else { return String::new() };
        let size = resolution(v.width, v.height);
        let mut inside = codec_name(&v.codec);
        let range = range_name(&v.range);
        if !range.is_empty() {
            inside = format!("{inside}, {range}");
        }
        if size.is_empty() { inside } else { format!("{size} ({inside})") }
    }

    /// "日本語 (AAC Stereo)" for the track that plays by default.
    pub fn audio_line(&self) -> String {
        let mut audio = self.streams.iter().filter(|s| s.kind == "Audio");
        let first = audio.clone().next();
        audio.find(|s| s.default).or(first).map(audio_name).unwrap_or_default()
    }

    /// "English (SRT)", and how many more there are.
    pub fn subtitle_line(&self) -> String {
        let subs: Vec<_> = self.streams.iter().filter(|s| s.kind == "Subtitle").collect();
        let Some(first) = subs.iter().find(|s| s.default).or(subs.first()) else { return String::new() };
        let more = if subs.len() > 1 { format!(" +{}", subs.len() - 1) } else { String::new() };
        format!("{} ({}){more}", language_name(&first.language), codec_name(&first.codec))
    }
}

pub fn read_streams(v: &Value) -> Vec<Stream> {
    v.list("MediaStreams")
        .iter()
        .map(|s| Stream {
            index: s.i("Index").unwrap_or(-1),
            kind: s.s("Type"),
            codec: s.s("Codec"),
            language: s.s("Language"),
            title: s.s("Title"),
            display: s.s("DisplayTitle"),
            channels: s.i("Channels").unwrap_or(0),
            height: s.i("Height").unwrap_or(0),
            width: s.i("Width").unwrap_or(0),
            range: s.s("VideoRangeType"),
            external: s.b("IsExternal").unwrap_or(false),
            default: s.b("IsDefault").unwrap_or(false),
            delivery_url: s.s("DeliveryUrl"),
        })
        .collect()
}

pub fn count(n: i64, what: &str) -> String {
    if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") }
}

/// Continue watching: part-way items first come from their own date, next episodes from when their
/// show was last watched; one entry per show, a part-way episode wins over the next one.
pub fn continue_watching(part: &[Item], next: &[Item]) -> Vec<Item> {
    let mut out = part.to_vec();
    for n in next {
        if !out.iter().any(|i| i.id == n.id || (!i.series_id.is_empty() && i.series_id == n.series_id)) {
            out.push(n.clone());
        }
    }
    out
}

pub fn resolution(w: i64, h: i64) -> String {
    // By width too: a 2.40:1 film in 1080p is only 800 lines high.
    match (w, h) {
        (0, 0) => String::new(),
        _ if w > 5000 || h > 2900 => "8K".into(),
        _ if w > 2700 || h > 1500 => "4K".into(),
        _ if w > 2000 || h > 1100 => "1440p".into(),
        _ if w > 1400 || h > 800 => "1080p".into(),
        _ if w > 1000 || h > 600 => "720p".into(),
        _ => format!("{h}p"),
    }
}

pub fn range_name(range: &str) -> &'static str {
    match range {
        r if r.starts_with("DOVI") => "Dolby Vision",
        r if r.starts_with("HDR10Plus") => "HDR10+",
        r if r.starts_with("HDR") => "HDR10",
        "HLG" => "HLG",
        _ => "",
    }
}

pub fn codec_name(codec: &str) -> String {
    match codec.to_ascii_lowercase().as_str() {
        "h264" | "avc" => "H.264".into(),
        "hevc" | "h265" => "HEVC".into(),
        "mpeg2video" => "MPEG-2".into(),
        "subrip" | "srt" => "SRT".into(),
        "pgssub" | "hdmv_pgs_subtitle" => "PGS".into(),
        "dvdsub" | "dvd_subtitle" => "VobSub".into(),
        "eac3" => "Dolby Digital+".into(),
        "ac3" => "Dolby Digital".into(),
        "truehd" => "TrueHD".into(),
        "dca" | "dts" => "DTS".into(),
        "opus" => "Opus".into(),
        c => c.to_ascii_uppercase(),
    }
}

pub fn audio_name(s: &Stream) -> String {
    let ch = match s.channels {
        0 => String::new(),
        1 => " Mono".into(),
        2 => " Stereo".into(),
        6 => " 5.1".into(),
        8 => " 7.1".into(),
        n => format!(" {n}ch"),
    };
    format!("{} ({}{ch})", language_name(&s.language), codec_name(&s.codec))
}

/// Languages the settings offer: Jellyfin's code and the language's own name.
pub const LANGUAGES: &[(&str, &str, &str)] = &[
    ("eng", "en", "English"),
    ("ger", "de", "Deutsch"),
    ("jpn", "ja", "日本語"),
    ("fre", "fr", "Français"),
    ("spa", "es", "Español"),
    ("ita", "it", "Italiano"),
    ("por", "pt", "Português"),
    ("dut", "nl", "Nederlands"),
    ("swe", "sv", "Svenska"),
    ("nor", "no", "Norsk"),
    ("dan", "da", "Dansk"),
    ("fin", "fi", "Suomi"),
    ("pol", "pl", "Polski"),
    ("cze", "cs", "Čeština"),
    ("hun", "hu", "Magyar"),
    ("rum", "ro", "Română"),
    ("gre", "el", "Ελληνικά"),
    ("rus", "ru", "Русский"),
    ("ukr", "uk", "Українська"),
    ("tur", "tr", "Türkçe"),
    ("kor", "ko", "한국어"),
    ("chi", "zh", "中文"),
];

pub fn language_name(code: &str) -> String {
    let c = code.to_ascii_lowercase();
    let c = match c.as_str() {
        "deu" => "ger",
        "fra" => "fre",
        "nld" => "dut",
        "ces" => "cze",
        "ron" => "rum",
        "ell" => "gre",
        "zho" => "chi",
        "nob" => "nor",
        "" | "und" => return "Unknown".into(),
        c => c,
    };
    LANGUAGES.iter().find(|l| l.0 == c || c.split('-').next() == Some(l.1)).map(|l| l.2.to_owned()).unwrap_or_else(|| c.to_uppercase())
}

/// Summaries sometimes carry HTML: line breaks become line breaks, the rest goes.
pub fn plain_text(s: &str) -> String {
    if !s.contains('<') && !s.contains('&') {
        return s.trim().to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let is_tag = after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match after.find('>') {
            Some(end) if is_tag => {
                let name = after[..end].trim_start_matches('/').to_ascii_lowercase();
                if (name.starts_with("br") || name == "p") && !out.ends_with('\n') && !out.is_empty() {
                    out.push('\n');
                }
                rest = &after[end + 1..];
            }
            _ => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    for (a, b) in [("&quot;", "\""), ("&#39;", "'"), ("&apos;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&amp;", "&")] {
        out = out.replace(a, b);
    }
    out.trim().to_owned()
}

/// "2h 7m", "25m"
pub fn duration(seconds: f64) -> String {
    let m = (seconds / 60.0).round() as i64;
    match (m / 60, m % 60) {
        _ if seconds <= 0.0 => String::new(),
        (0, 0) => "1m".into(),
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// "1:02:07", "25:00"
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as i64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_or_changed_fields_never_break_an_item() {
        let i = Item::read(&json!({
            "Id": "a", "Name": "Raw", "Type": "HologramOfTheFuture", "ProductionYear": "2017",
            "RunTimeTicks": {"now": "an object"}, "Genres": "not a list", "People": null, "NewIn13": [1, 2],
            "UserData": "gone", "ImageTags": []
        }));
        assert_eq!((i.name.as_str(), i.kind, i.year, i.runtime), ("Raw", Kind::Other, Some(2017), 0.0));
        assert_eq!(Item::read(&Value::Null), Item::default());
    }

    #[test]
    fn subtitles_under_posters_match_the_design() {
        let show = |c, e| Item { kind: Kind::Series, children: Some(c), episodes: Some(e), ..Default::default() }.subtitle();
        assert_eq!(show(5, 153), "5 seasons");
        assert_eq!(show(1, 26), "26 episodes");
        assert_eq!(Item { kind: Kind::Movie, year: Some(2017), ..Default::default() }.subtitle(), "2017");
    }

    #[test]
    fn years_of_a_show() {
        let s = Item { kind: Kind::Series, year: Some(2005), end_year: Some(2017), ..Default::default() };
        assert_eq!(s.years(), "2005 - 2017");
        assert_eq!(Item { end_year: Some(2005), ..s.clone() }.years(), "2005");
        assert_eq!(Item { end_year: None, continuing: true, ..s }.years(), "2005 - now");
    }

    #[test]
    fn media_lines() {
        let i = Item::read(&json!({"MediaStreams": [
            {"Type": "Video", "Codec": "h264", "Width": 1920, "Height": 800, "VideoRangeType": "SDR"},
            {"Type": "Audio", "Codec": "aac", "Channels": 2, "Language": "jpn"},
            {"Type": "Subtitle", "Codec": "subrip", "Language": "eng"}]}));
        assert_eq!(i.video_line(), "1080p (H.264)");
        assert_eq!(i.audio_line(), "日本語 (AAC Stereo)");
        assert_eq!(i.subtitle_line(), "English (SRT)");
    }

    #[test]
    fn html_in_summaries() {
        assert_eq!(plain_text("One.<br><br/>Two <i>three</i> &amp; 1 < 2"), "One.\nTwo three & 1 < 2");
    }

    #[test]
    fn one_entry_per_show_in_continue_watching() {
        let ep = |id: &str, s: &str| Item { id: id.into(), series_id: s.into(), ..Default::default() };
        let got = continue_watching(&[ep("1", "a")], &[ep("2", "a"), ep("3", "b")]);
        assert_eq!(got.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["1", "3"]);
    }

    #[test]
    fn times() {
        assert_eq!((duration(7620.0), duration(1500.0), clock(3727.0), clock(65.0)), ("2h 7m".into(), "25m".into(), "1:02:07".into(), "1:05".into()));
    }

    #[test]
    fn the_director_comes_first_and_nobody_twice() {
        let p = |name: &str, kind: &str| Person { id: name.into(), name: name.into(), kind: kind.into(), ..Default::default() };
        let i = Item { people: vec![p("Ayako", "Actor"), p("Shunji", "Director"), p("Shunji", "Writer")], ..Default::default() };
        let names: Vec<_> = i.credits().iter().map(|p| (p.name.as_str(), p.kind.as_str())).collect();
        assert_eq!(names, [("Shunji", "Director"), ("Ayako", "Actor")]);
    }
}
