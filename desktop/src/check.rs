//! `rollback --check-server ADDRESS USER PASSWORD`: every kind of call Rollback makes, against a
//! real server, with a line for each. Run weekly against the newest Jellyfin (desktop.yml), and
//! useful after updating your own. It plays the first film for a moment and puts everything it
//! changes back.

use crate::{
    api::{Api, Browse, Query, enc, tidy_address},
    images::Pic,
    model::{Item, Json, Kind},
    rules,
};
use serde_json::{Value, json};

struct Report {
    bad: usize,
}

impl Report {
    fn line<T>(&mut self, what: &str, r: Result<T, String>) -> Option<T> {
        match r {
            Ok(v) => {
                println!("  ok    {what}");
                Some(v)
            }
            Err(e) => {
                self.bad += 1;
                println!("  FAIL  {what}: {e}");
                None
            }
        }
    }
}

pub fn run(args: &[String]) -> bool {
    let [address, user, password] = args else {
        println!("Usage: rollback --check-server ADDRESS USER PASSWORD");
        return false;
    };
    let mut r = Report { bad: 0 };
    let mut api = Api::new(&tidy_address(address), "rollback-check");
    let Some(info) = r.line("server answers", api.public_info().map_err(|e| e.to_string())) else { return false };
    println!("        Jellyfin {} ({})", info.s("Version"), info.s("ServerName"));
    let Some(me) = r.line("sign in", api.sign_in(user, password).map_err(|e| e.to_string())) else { return false };
    (api.token, api.user_id) = (Some(me.token), me.user_id);

    // Each query must answer at its first address: a fallback means something has moved.
    let ask = |r: &mut Report, q: Query, need: bool| -> Vec<Item> {
        let name = format!("{q:?}").chars().take(60).collect::<String>();
        let path = &api.paths(&q)[0];
        let a = api.get(path).map(Api::read).map_err(|e| e.to_string());
        let a = a.and_then(|a| {
            let bad = need && a.items.iter().any(|i| i.id.is_empty() || i.name.is_empty());
            if bad || need && a.items.is_empty() { Err("the answer isn't what it used to be".into()) } else { Ok(a) }
        });
        r.line(&name, a).map(|a| a.items).unwrap_or_default()
    };
    ask(&mut r, Query::Me, true);
    ask(&mut r, Query::ServerInfo, false);
    ask(&mut r, Query::Sessions, false);
    ask(&mut r, Query::Tasks, false);
    ask(&mut r, Query::Resume, false);
    ask(&mut r, Query::NextUp, false);
    let views = ask(&mut r, Query::Views, true);
    let mut film = None;
    let mut show = None;
    for v in &views {
        let b = Browse { parent: v.id.clone(), collection: v.collection.clone(), ..Default::default() };
        if !matches!(v.collection.as_str(), "movies" | "tvshows" | "music") {
            continue;
        }
        let items = ask(&mut r, Query::Library(b, 0), true);
        ask(&mut r, Query::Latest(v.id.clone()), false);
        ask(&mut r, Query::Cover(v.id.clone()), true);
        ask(&mut r, Query::Genres(v.id.clone()), false);
        film = film.or(items.iter().find(|i| i.kind == Kind::Movie).cloned());
        show = show.or(items.iter().find(|i| i.kind == Kind::Series).cloned());
        if let Some(a) = items.iter().find(|i| i.kind == Kind::Album) {
            ask(&mut r, Query::Tracks(a.id.clone()), true);
        }
    }
    if let Some(s) = &show {
        let seasons = ask(&mut r, Query::Seasons(s.id.clone()), true);
        if let Some(first) = seasons.first() {
            ask(&mut r, Query::Episodes(s.id.clone(), first.id.clone()), true);
        }
        let q = api.queue_for(s, false).map_err(|e| e.to_string());
        r.line("what a show plays next", q);
    }
    if let Some(f) = &film {
        ask(&mut r, Query::Search(f.name.clone()), true);
        ask(&mut r, Query::People("a".into()), false);
        ask(&mut r, Query::Similar(f.id.clone()), false);
        let full = ask(&mut r, Query::Item(f.id.clone()), true).into_iter().next().unwrap_or_default();
        r.line("a film's streams", if full.streams.is_empty() { Err("none".into()) } else { Ok(()) });
        if let Some(Pic(id, kind, tag)) = Pic::poster(&full) {
            let b = api.bytes(&format!("/Items/{id}/Images/{kind}?fillWidth=224&fillHeight=338&quality=90&format=Jpg&tag={}", enc(&tag)));
            r.line("a poster", b.map_err(|e| e.to_string()).and_then(|b| image::load_from_memory(&b).map_err(|e| e.to_string())));
        }
        change_and_undo(&mut r, &api, &full);
        play(&mut r, &api, &full);
    }
    let was = api.get("/Users/Me").ok().and_then(|m| m.get("Configuration")?.b("HidePlayedInLatest"));
    r.line(
        "save one of my settings",
        match was {
            None => Err("not found".into()),
            Some(on) => api.set_preference("HidePlayedInLatest", json!(!on)).map_err(|e| e.to_string()).and_then(|_| {
                let now = api.get("/Users/Me").ok().and_then(|m| m.get("Configuration")?.b("HidePlayedInLatest"));
                let _ = api.set_preference("HidePlayedInLatest", json!(on));
                if now == Some(!on) { Ok(()) } else { Err("it didn't stick".into()) }
            }),
        },
    );
    r.line("sign out", api.post("/Sessions/Logout", None).map_err(|e| e.to_string()));
    println!("{}", if r.bad == 0 { "Everything works.".into() } else { format!("{} didn't work.", r.bad) });
    r.bad == 0
}

fn change_and_undo(r: &mut Report, api: &Api, f: &Item) {
    let state = || api.ask(&Query::Item(f.id.clone())).ok().and_then(|a| a.items.into_iter().next()).unwrap_or_default();
    type Set = Box<dyn Fn(&Api, bool) -> crate::api::Result<Value>>;
    let id = f.id.clone();
    let id2 = f.id.clone();
    type Read = fn(&Item) -> bool;
    let both: [(&str, bool, Set, Read); 2] = [
        ("mark watched", f.played, Box::new(move |a, on| a.set_played(&id, on)), |i| i.played),
        ("favorite", f.favorite, Box::new(move |a, on| a.set_favorite(&id2, on)), |i| i.favorite),
    ];
    for (what, was, set, read) in both {
        let done = set(api, !was).map_err(|e| e.to_string()).and_then(|_| if read(&state()) != was { Ok(()) } else { Err("it didn't stick".into()) });
        let _ = set(api, was);
        r.line(what, done);
    }
    // (A rating can't be taken away again: only checked where there is one.)
    if let Some(old) = f.my_rating {
        r.line("rate", api.set_rating(&f.id, old).map_err(|e| e.to_string()));
    }
}

fn play(r: &mut Report, api: &Api, f: &Item) {
    if let Some(p) = r.line("play the original", api.playable(f, false, None, None).map_err(|e| e.to_string())) {
        let start = api.first_bytes(&p.url).map_err(|e| e.to_string());
        r.line("its first bytes", start.and_then(|b| if b.len() > 1000 { Ok(()) } else { Err("empty".into()) }));
        for (_, title, _) in &p.external_subtitles {
            println!("        subtitle file: {title}");
        }
        for what in ["", "/Progress", "/Stopped"] {
            let name = format!("report playing{what}");
            r.line(&name, api.report(what, &f.id, &p, rules::resume_at(f.position, f.runtime), false, p.audio, p.subtitle).map_err(|e| e.to_string()));
        }
    }
    if let Some(p) = r.line("play the server's version", api.playable(f, true, None, None).map_err(|e| e.to_string())) {
        let list = api.first_bytes(&p.url).map_err(|e| e.to_string());
        r.line("its playlist", list.and_then(|b| if b.starts_with(b"#EXTM3U") { Ok(()) } else { Err("not a playlist".into()) }));
        let _ = api.report("/Stopped", &f.id, &p, 0.0, false, p.audio, p.subtitle);
    }
}
