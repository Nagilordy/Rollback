#!/usr/bin/env python3
"""Sets up a fresh Jellyfin for `rollback --check-server`: a user, small libraries, one scan.

    python3 test_server.py media DIR            makes the media (needs ffmpeg)
    python3 test_server.py setup URL MEDIA_DIR  first-run wizard, libraries, scan
                                                (MEDIA_DIR as the server sees it)

Used by .github/workflows/desktop.yml. The user is "tester" with password "tester".
"""
import json, os, subprocess, sys, time, urllib.error, urllib.parse, urllib.request

WHO = 'MediaBrowser Client="Setup", Device="CI", DeviceId="setup", Version="1"'
token = None


def ffmpeg(*args):
    subprocess.run(['ffmpeg', '-v', 'error', '-y', *args], check=True)


def media(root):
    subtitle = os.path.join(root, 'line.srt')
    os.makedirs(root, exist_ok=True)
    with open(subtitle, 'w') as f:
        f.write('1\n00:00:01,000 --> 00:00:09,000\nHello\n')
    film = os.path.join(root, 'film.mkv')
    ffmpeg('-f', 'lavfi', '-i', 'testsrc2=s=640x360:r=24:d=90', '-f', 'lavfi', '-i', 'sine=d=90', '-i', subtitle,
           '-map', '0:v', '-map', '1:a', '-map', '2:s', '-c:v', 'libx264', '-preset', 'ultrafast', '-c:a', 'aac', '-c:s', 'srt',
           '-metadata:s:s:0', 'language=eng', film)
    os.remove(subtitle)
    places = ['Movies/Raw (2016)/Raw (2016)', 'Movies/Alien (1979)/Alien (1979)']
    places += [f'Shows/Hell Girl/Season {s:02}/Hell Girl S{s:02}E{e:02}' for s in (1, 2) for e in (1, 2, 3)]
    for p in places:
        folder = os.path.join(root, os.path.dirname(p))
        os.makedirs(folder, exist_ok=True)
        os.link(film, os.path.join(root, p + '.mkv'))
    for folder in ('Movies/Raw (2016)', 'Movies/Alien (1979)', 'Shows/Hell Girl', 'Music/Someone/First'):
        os.makedirs(os.path.join(root, folder), exist_ok=True)
        ffmpeg('-f', 'lavfi', '-i', 'testsrc2=s=400x600', '-frames:v', '1', os.path.join(root, folder, 'folder.jpg'))
    for n in (1, 2):
        ffmpeg('-f', 'lavfi', '-i', f'sine=f={n * 220}:d=10', '-metadata', f'title=Track {n}', '-metadata', 'album=First',
               '-metadata', 'artist=Someone', '-metadata', 'album_artist=Someone', '-metadata', f'track={n}',
               os.path.join(root, f'Music/Someone/First/{n:02}.flac'))
    os.remove(film)


def call(base, method, path, body=None):
    headers = {'Authorization': WHO + (f', Token="{token}"' if token else ''), 'Content-Type': 'application/json'}
    data = json.dumps(body).encode() if body is not None else (None if method == 'GET' else b'')
    raw = urllib.request.urlopen(urllib.request.Request(base + path, data=data, headers=headers, method=method), timeout=60).read()
    return json.loads(raw) if raw else None


def setup(base, root):
    global token
    for _ in range(90):  # the server may still be starting
        try:
            call(base, 'GET', '/Startup/Configuration')
            break
        except (OSError, urllib.error.URLError, ValueError):
            time.sleep(2)
    call(base, 'POST', '/Startup/Configuration', {'UICulture': 'en-US', 'MetadataCountryCode': 'US', 'PreferredMetadataLanguage': 'en'})
    call(base, 'GET', '/Startup/User')
    call(base, 'POST', '/Startup/User', {'Name': 'tester', 'Password': 'tester'})
    call(base, 'POST', '/Startup/Complete')
    token = call(base, 'POST', '/Users/AuthenticateByName', {'Username': 'tester', 'Pw': 'tester'})['AccessToken']
    for name, kind in (('Movies', 'movies'), ('Shows', 'tvshows'), ('Music', 'music')):
        query = urllib.parse.urlencode({'name': name, 'collectionType': kind, 'refreshLibrary': 'false'})
        call(base, 'POST', '/Library/VirtualFolders?' + query,
             {'LibraryOptions': {'EnableInternetProviders': False, 'PathInfos': [{'Path': f'{root}/{name}'}]}})
    call(base, 'POST', '/Library/Refresh')
    for _ in range(120):
        time.sleep(2)
        counts = call(base, 'GET', '/Items/Counts')
        scan = next(t for t in call(base, 'GET', '/ScheduledTasks') if t['Key'] == 'RefreshLibrary')
        if scan['State'] == 'Idle' and counts['MovieCount'] >= 2 and counts['EpisodeCount'] >= 6 and counts['SongCount'] >= 2:
            print('Ready:', counts)
            return
    sys.exit('The scan did not find the media')


if __name__ == '__main__':
    if len(sys.argv) == 3 and sys.argv[1] == 'media':
        media(sys.argv[2])
    elif len(sys.argv) == 4 and sys.argv[1] == 'setup':
        setup(sys.argv[2].rstrip('/'), sys.argv[3])
    else:
        sys.exit(__doc__)
