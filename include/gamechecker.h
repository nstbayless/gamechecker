/* gamechecker: identify game ROMs and disc images.
 *
 * Link with -lgamechecker (libgamechecker.so / .dylib / gamechecker.dll, or the static
 * libgamechecker.a with -lpthread -ldl -lm). All strings are UTF-8. Functions that can fail take
 * `char **err`: on failure they return NULL (or -1) and set *err to a message to be freed with
 * gamechecker_string_free; err may be NULL. A context may be used from several threads; calls on
 * it take turns.
 */
#ifndef GAMECHECKER_H
#define GAMECHECKER_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct gamechecker gamechecker;
typedef struct gamechecker_value gamechecker_value;

enum {
    GAMECHECKER_MISSING = -1,
    GAMECHECKER_NULL = 0,
    GAMECHECKER_BOOL = 1,
    GAMECHECKER_NUMBER = 2,
    GAMECHECKER_STRING = 3,
    GAMECHECKER_ARRAY = 4,
    GAMECHECKER_OBJECT = 5
};

/* Open the databases: libretro's index (required) and RetroAchievements' list (used if present).
 * NULL means the default place ($GAMECHECKER_DB, $GAMECHECKER_RA_DB, else the cache folder). */
gamechecker *gamechecker_open(const char *db, const char *ra, char **err);
void gamechecker_close(gamechecker *ctx);

/* What a file is. The result has: path, certainty ("found", "unsure", "not found"), id,
 * system {id, name, certainty}, name, title, region, tags[], serial, matched_by[], sha1,
 * matched_bytes, based_on, database, metadata {}, series[], genres[], licenses[], developers[], publishers[], hubs[], hub_links[] {id, kind, name, url, badge}, also_matches[], notes[]. */
char *gamechecker_identify_json(gamechecker *ctx, const char *path, char **err);
gamechecker_value *gamechecker_identify(gamechecker *ctx, const char *path, char **err);
/* The same without reading all of the file: by header, name and size. Never "found", except for archives. */
char *gamechecker_identify_quick_json(gamechecker *ctx, const char *path, char **err);

/* Pictures of a game, given its result as JSON: {"boxart": [{url, release}, ...], "title_screen",
 * "screenshot", "logo"}, likely addresses without using the network; or, from find_artwork,
 * {"boxart": {url, release} or null, ...} as checked with the server. */
char *gamechecker_artwork_json(gamechecker *ctx, const char *game_json, char **err);
char *gamechecker_find_artwork_json(gamechecker *ctx, const char *game_json, char **err);
/* RetroArch menu icons: {"system": url, "game": url}, or {}. theme: NULL = "monochrome". */
char *gamechecker_system_icons_json(const char *system_id, const char *theme);

/* The databases: [{id, name, url, homepage, path, required, needs_key, installed}], installed
 * being seconds since 1970 or null. Paths as for gamechecker_open. */
char *gamechecker_sources_json(const char *db, const char *ra);
/* 1 if the server has a newer copy (or none is installed), 0 if not, -1 if it does not say or on error. */
int gamechecker_update_available(const char *source_id, const char *db, const char *ra, char **err);
/* Download and convert "libretro" (~54 MB download, ~210 MB index), "retroachievements",
 * "retroachievements-hubs" (series, genres, developers, publishers, licenses, hacks; needs a key, below; ~70 minutes), or NULL for all
 * (the hubs only if a key is set). The old copy stays until the new one is complete. 0 on success,
 * -1 on failure. */
int gamechecker_update(const char *source_id, const char *db, const char *ra, char **err);

/* The RetroAchievements web API key (settings page of a RetroAchievements account), needed only
 * to download "retroachievements-hubs". Kept for this process, never written to disk; NULL or ""
 * forgets it. Without one, $GAMECHECKER_RA_KEY is used. */
void gamechecker_set_retroachievements_key(const char *key);
/* 1 if a key is set, here or in $GAMECHECKER_RA_KEY; else 0. */
int gamechecker_has_retroachievements_key(void);

/* Candidate ROMs under a folder as a JSON array of paths relative to it: leaves out saves,
 * pictures, documents and the track files of .cue/.gdi sheets. */
char *gamechecker_list_roms_json(const char *folder, char **err);

void gamechecker_string_free(char *s);
const char *gamechecker_version(void);

/* Value trees. `path` picks a part: keys and array indices joined by '.', such as "system.id",
 * "tags.0" or "metadata.genre"; NULL or "" is the value itself. Strings and parts are borrowed:
 * valid until the whole tree is freed with gamechecker_value_free (never free a part). */
gamechecker_value *gamechecker_parse(const char *json, char **err);
void gamechecker_value_free(gamechecker_value *v);
const gamechecker_value *gamechecker_value_at(const gamechecker_value *v, const char *path);
int gamechecker_type(const gamechecker_value *v, const char *path);
const char *gamechecker_string(const gamechecker_value *v, const char *path); /* NULL if not a string */
double gamechecker_number(const gamechecker_value *v, const char *path);      /* 0 if not a number */
size_t gamechecker_count(const gamechecker_value *v, const char *path);       /* array or object size */
const char *gamechecker_key(const gamechecker_value *v, const char *path, size_t index);
const gamechecker_value *gamechecker_child(const gamechecker_value *v, const char *path, size_t index);
char *gamechecker_json(const gamechecker_value *v, const char *path);         /* free with gamechecker_string_free */

#ifdef __cplusplus
}
#endif
#endif
