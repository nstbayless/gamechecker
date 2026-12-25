// Package gamechecker identifies game ROMs and disc images (cgo binding of the Rust library).
//
//	gc, err := gamechecker.Open("", "")
//	defer gc.Close()
//	game, err := gc.Identify("Super Mario Land (World).gb")
//	fmt.Println(game.Certainty, game.System.ID, game.Name)
//
// Build with CGO_CFLAGS=-I<repo>/include and CGO_LDFLAGS="-L<target dir> -lgamechecker".
package gamechecker

/*
#cgo LDFLAGS: -lgamechecker
#include <stdlib.h>
#include <gamechecker.h>
*/
import "C"

import (
	"encoding/json"
	"errors"
	"sync"
	"unsafe"
)

// System is the game's platform, with how sure that is.
type System struct {
	ID        *string `json:"id"`
	Name      *string `json:"name"`
	Certainty string  `json:"certainty"`
}

// Game is what a file is. Certainty is "found", "unsure" or "not found".
type Game struct {
	Path         string                 `json:"path"`
	Certainty    string                 `json:"certainty"`
	ID           *string                `json:"id"`
	System       System                 `json:"system"`
	Name         *string                `json:"name"`
	Title        *string                `json:"title"`
	Region       *string                `json:"region"`
	Tags         []string               `json:"tags"`
	Serial       *string                `json:"serial"`
	MatchedBy    []string               `json:"matched_by"`
	SHA1         *string                `json:"sha1"`
	MatchedBytes uint64                 `json:"matched_bytes"`
	BasedOn      *string                `json:"based_on"`
	Database     *string                `json:"database"`
	Metadata     map[string]interface{} `json:"metadata"`
	Series       []string               `json:"series"`
	Genres       []string               `json:"genres"`
	Licenses     []string               `json:"licenses"`
	Developers   []string               `json:"developers"`
	Publishers   []string               `json:"publishers"`
	Hubs         []string               `json:"hubs"`
	HubLinks     []HubRef               `json:"hub_links"`
	AlsoMatches  []string               `json:"also_matches"`
	Notes        []string               `json:"notes"`
}

// HubRef is a RetroAchievements hub a game is in: its page, and its badge picture if known.
type HubRef struct {
	ID    int64   `json:"id"`
	Kind  string  `json:"kind"`
	Name  string  `json:"name"`
	URL   string  `json:"url"`
	Badge *string `json:"badge"`
}

// Art is a picture's address and the release it is filed under.
type Art struct {
	URL     string `json:"url"`
	Release string `json:"release"`
}

// Source is a database: where it comes from and where it is kept.
type Source struct {
	ID        string `json:"id"`
	Name      string `json:"name"`
	URL       string `json:"url"`
	Homepage  string `json:"homepage"`
	Path      string `json:"path"`
	Required  bool   `json:"required"`
	NeedsKey  bool   `json:"needs_key"`
	Installed *int64 `json:"installed"`
}

// Checker holds the databases open.
type Checker struct {
	mu sync.Mutex
	h  *C.gamechecker
}

func cstr(s string) *C.char {
	if s == "" {
		return nil
	}
	return C.CString(s)
}

func free(p *C.char) {
	if p != nil {
		C.free(unsafe.Pointer(p))
	}
}

func take(s *C.char, err *C.char) (string, error) {
	if err != nil {
		msg := C.GoString(err)
		C.gamechecker_string_free(err)
		if s != nil {
			C.gamechecker_string_free(s)
		}
		return "", errors.New(msg)
	}
	if s == nil {
		return "", errors.New("gamechecker: no result")
	}
	out := C.GoString(s)
	C.gamechecker_string_free(s)
	return out, nil
}

// Open opens libretro's index (db) and RetroAchievements' list (ra); "" means the default place.
func Open(db, ra string) (*Checker, error) {
	cdb, cra := cstr(db), cstr(ra)
	defer free(cdb)
	defer free(cra)
	var err *C.char
	h := C.gamechecker_open(cdb, cra, &err)
	if h == nil {
		_, e := take(nil, err)
		return nil, e
	}
	return &Checker{h: h}, nil
}

// Close frees the databases.
func (c *Checker) Close() {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.h != nil {
		C.gamechecker_close(c.h)
		c.h = nil
	}
}

func (c *Checker) call(f func(h *C.gamechecker, err **C.char) *C.char) (string, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.h == nil {
		return "", errors.New("gamechecker: closed")
	}
	var err *C.char
	s := f(c.h, &err)
	return take(s, err)
}

// Identify says what a file is.
func (c *Checker) Identify(path string) (*Game, error) {
	p := C.CString(path)
	defer free(p)
	s, err := c.call(func(h *C.gamechecker, e **C.char) *C.char { return C.gamechecker_identify_json(h, p, e) })
	if err != nil {
		return nil, err
	}
	var g Game
	return &g, json.Unmarshal([]byte(s), &g)
}

func (c *Checker) art(g *Game, find bool) (string, error) {
	b, err := json.Marshal(g)
	if err != nil {
		return "", err
	}
	p := C.CString(string(b))
	defer free(p)
	return c.call(func(h *C.gamechecker, e **C.char) *C.char {
		if find {
			return C.gamechecker_find_artwork_json(h, p, e)
		}
		return C.gamechecker_artwork_json(h, p, e)
	})
}

// Artwork gives likely picture addresses by kind ("boxart", "title_screen", "screenshot",
// "logo"), best first, without using the network.
func (c *Checker) Artwork(g *Game) (map[string][]Art, error) {
	s, err := c.art(g, false)
	if err != nil {
		return nil, err
	}
	var out map[string][]Art
	return out, json.Unmarshal([]byte(s), &out)
}

// FindArtwork asks the server which pictures exist; nil where there is none.
func (c *Checker) FindArtwork(g *Game) (map[string]*Art, error) {
	s, err := c.art(g, true)
	if err != nil {
		return nil, err
	}
	var out map[string]*Art
	return out, json.Unmarshal([]byte(s), &out)
}

// SystemIcons gives RetroArch's menu icons of a system: "system" and "game" addresses.
func SystemIcons(systemID, theme string) map[string]string {
	s, t := C.CString(systemID), cstr(theme)
	defer free(s)
	defer free(t)
	out := map[string]string{}
	if j, err := take(C.gamechecker_system_icons_json(s, t), nil); err == nil {
		_ = json.Unmarshal([]byte(j), &out)
	}
	return out
}

// Sources lists the databases; "" means the default place.
func Sources(db, ra string) ([]Source, error) {
	cdb, cra := cstr(db), cstr(ra)
	defer free(cdb)
	defer free(cra)
	j, err := take(C.gamechecker_sources_json(cdb, cra), nil)
	if err != nil {
		return nil, err
	}
	var out []Source
	return out, json.Unmarshal([]byte(j), &out)
}

// Update downloads and converts "libretro", "retroachievements", "retroachievements-hubs"
// (series, genres, developers ...; needs SetRetroAchievementsKey), or all (""; the hubs only if a key is set).
func Update(sourceID, db, ra string) error {
	s, cdb, cra := cstr(sourceID), cstr(db), cstr(ra)
	defer free(s)
	defer free(cdb)
	defer free(cra)
	var err *C.char
	if C.gamechecker_update(s, cdb, cra, &err) != 0 {
		_, e := take(nil, err)
		return e
	}
	return nil
}

// SetRetroAchievementsKey sets the RetroAchievements web API key (from your RetroAchievements
// settings page), needed only to download "retroachievements-hubs". It is kept for this process
// and never saved; "" forgets it, falling back to $GAMECHECKER_RA_KEY.
func SetRetroAchievementsKey(key string) {
	k := cstr(key)
	defer free(k)
	C.gamechecker_set_retroachievements_key(k)
}

// HasRetroAchievementsKey says whether a key is set, here or in $GAMECHECKER_RA_KEY.
func HasRetroAchievementsKey() bool {
	return C.gamechecker_has_retroachievements_key() != 0
}

// ListRoms gives the candidate ROMs under a folder, relative to it.
func ListRoms(folder string) ([]string, error) {
	f := C.CString(folder)
	defer free(f)
	var err *C.char
	j, e := take(C.gamechecker_list_roms_json(f, &err), err)
	if e != nil {
		return nil, e
	}
	var out []string
	return out, json.Unmarshal([]byte(j), &out)
}

// Version of the library.
func Version() string {
	return C.GoString(C.gamechecker_version())
}
