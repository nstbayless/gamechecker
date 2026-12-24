/* cc example.c -I../../include -L$TARGET -lgamechecker -o example && ./example FILE...
 * Prints what each file is, and checks the value API against the JSON one. */
#include <gamechecker.h>
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    char *err = NULL;
    gamechecker *gc = gamechecker_open(NULL, NULL, &err);
    if (!gc) {
        fprintf(stderr, "%s\n", err);
        gamechecker_string_free(err);
        return 1;
    }
    printf("gamechecker %s\n", gamechecker_version());
    int status = 0;
    for (int i = 1; i < argc; i++) {
        gamechecker_value *g = gamechecker_identify(gc, argv[i], &err);
        if (!g) {
            fprintf(stderr, "%s: %s\n", argv[i], err);
            gamechecker_string_free(err);
            status = 1;
            continue;
        }
        const char *name = gamechecker_string(g, "name");
        printf("%-10s %-10s %s  [%s]\n", gamechecker_string(g, "certainty"),
               gamechecker_type(g, "system.id") == GAMECHECKER_STRING ? gamechecker_string(g, "system.id") : "?",
               name ? name : "-", argv[i]);
        for (size_t t = 0; t < gamechecker_count(g, "tags"); t++)
            printf("    tag %s\n", gamechecker_string(gamechecker_child(g, "tags", t), NULL));
        const gamechecker_value *meta = gamechecker_value_at(g, "metadata");
        for (size_t k = 0; k < gamechecker_count(meta, NULL); k++) {
            char *j = gamechecker_json(gamechecker_child(meta, NULL, k), NULL);
            printf("    %s = %s\n", gamechecker_key(meta, NULL, k), j);
            gamechecker_string_free(j);
        }
        /* the two APIs agree */
        char *a = gamechecker_json(g, NULL), *b = gamechecker_identify_json(gc, argv[i], NULL);
        if (!b || strcmp(a, b) != 0) {
            fprintf(stderr, "%s: value and JSON results differ\n", argv[i]);
            status = 1;
        }
        char *art = gamechecker_artwork_json(gc, a, NULL);
        printf("    artwork %.100s...\n", art ? art : "(none)");
        gamechecker_string_free(art);
        gamechecker_string_free(a);
        gamechecker_string_free(b);
        gamechecker_value_free(g);
    }
    if (gamechecker_identify(gc, "/nonexistent/file.gba", &err) || !err) {
        fprintf(stderr, "a missing file should fail\n");
        status = 1;
    }
    gamechecker_string_free(err);
    char *icons = gamechecker_system_icons_json("snes", NULL);
    printf("icons %s\n", icons);
    gamechecker_string_free(icons);
    gamechecker_close(gc);
    return status;
}
