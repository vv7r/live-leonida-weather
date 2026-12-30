/*
 * A stand-in VISE host and a stand-in Kerosene, to run the built plugin without the game.
 *
 * It is compiled against the real vise.h and kerosene_addon.h, so it checks that the
 * plugin's Rust transcriptions of both interfaces agree with the C headers. As a VISE
 * host it loads the plugin, initialises it, ticks it, sends it mission events, draws its
 * notification and unloads it, printing each native the plugin asks for with its cells.
 * As Kerosene it asks the addon who it is, lets it build its page, then uses the page as
 * a player would: reads the live rows, flips a switch, changes a number, types a city,
 * and presses Turn Everything Off. The plugin does its real work meanwhile, so this makes
 * a few real requests to Open-Meteo: it needs a network, and fails without one.
 *
 *   gcc -O1 -I <vise.h's folder> -I <kerosene_addon.h's folder> test/vise_host_sim.c -o vise_host_sim.exe
 *   vise_host_sim.exe <folder>\LiveLeonidaWeather.asi [seconds]
 *
 * Exit code 0 when everything above went as it should.
 * Windows only (LoadLibrary).
 */
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define VISE_BUILDING_CORE /* this file plays the host */
#include "vise.h"
#include "kerosene_addon.h"

/* Ids of game build 1794606036, from the ViceHook SDK's natives.h. Only their names
 * matter to the plugin: it asks for them with resolve_native_name. */
typedef struct known_native {
    const char *name;
    uint64_t id;
    int float_cell; /* the cell to print as a float, or -1 */
} known_native;

static const known_native NATIVES[] = {
    {"MISC::SET_WEATHER_TYPE", 0x01F6A4A5A6E8B0E5ull, 4},
    {"MISC::SET_WIND_SPEED", 0x23FB56602FF3D27Dull, 0},
    {"CLOCK::SET_CLOCK_TIME", 0x04D21127C5AD3A60ull, -1},
    {"MISC::CLEAR_WEATHER_TYPE_PERSIST", 0xECE1B51627A201A3ull, -1},
};
#define NATIVE_COUNT (sizeof(NATIVES) / sizeof(NATIVES[0]))

#define MAX_EVENTS 8
static struct {
    vise_tick_fn tick;
    void *tick_user;
    vise_hud_fn hud;
    void *hud_user;
    vise_event_fn events[MAX_EVENTS];
    char event_names[MAX_EVENTS][VISE_EVENT_MAX_NAME_BYTES + 1];
    int event_live[MAX_EVENTS];
    int native_calls[NATIVE_COUNT];
    int unknown_natives;
    int texts_drawn;
    int next_handle;
} g;

static vise_handle_t new_handle(void)
{
    vise_handle_t handle = {(uint32_t)++g.next_handle, 1};
    return handle;
}

static void VISE_CALL host_log(void *ctx, vise_log_level_t level, vise_str_view_t message)
{
    (void)ctx;
    printf("  host log (%d): %.*s\n", (int)level, (int)message.len, message.data);
}

static vise_status_t VISE_CALL host_register_tick(void *ctx, vise_tick_fn fn, void *user, vise_handle_t *out)
{
    (void)ctx;
    g.tick = fn;
    g.tick_user = user;
    *out = new_handle();
    printf("  register_tick -> handle %u\n", out->id);
    return VISE_OK;
}

static vise_status_t VISE_CALL host_unregister_tick(void *ctx, vise_handle_t handle)
{
    (void)ctx;
    printf("  unregister_tick(%u)\n", handle.id);
    g.tick = NULL;
    return VISE_OK;
}

static vise_status_t VISE_CALL host_query_capability(void *ctx, vise_str_view_t name, int32_t *out_present)
{
    (void)ctx;
    *out_present = name.len == 12 && memcmp(name.data, "overlay_draw", 12) == 0;
    printf("  query_capability(%.*s) -> %d\n", (int)name.len, name.data, (int)*out_present);
    return VISE_OK;
}

static vise_status_t VISE_CALL host_resolve_native_name(void *ctx, vise_str_view_t name, uint64_t *out_hash)
{
    (void)ctx;
    for (size_t i = 0; i < NATIVE_COUNT; ++i) {
        if (strlen(NATIVES[i].name) == name.len && memcmp(NATIVES[i].name, name.data, name.len) == 0) {
            *out_hash = NATIVES[i].id;
            printf("  resolve_native_name(%.*s) -> 0x%016llX\n", (int)name.len, name.data,
                   (unsigned long long)NATIVES[i].id);
            return VISE_OK;
        }
    }
    printf("  resolve_native_name(%.*s) -> not found\n", (int)name.len, name.data);
    return VISE_ERR_NOT_FOUND;
}

static vise_status_t VISE_CALL host_invoke_native(void *ctx, uint64_t native_hash, vise_native_ctx_v1 *call)
{
    (void)ctx;
    if (!call || call->size != sizeof(vise_native_ctx_v1) || call->arg_count > VISE_NATIVE_MAX_ARGS) {
        printf("  invoke_native: BAD CONTEXT (size %u)\n", call ? call->size : 0u);
        return VISE_ERR_INVALID_ARG;
    }
    const known_native *native = NULL;
    for (size_t i = 0; i < NATIVE_COUNT; ++i) {
        if (NATIVES[i].id == native_hash) {
            native = &NATIVES[i];
            g.native_calls[i]++;
        }
    }
    if (!native) {
        g.unknown_natives++;
        printf("  native 0x%016llX: NOT ONE THE PLUGIN MAY CALL\n", (unsigned long long)native_hash);
        return VISE_ERR_NOT_FOUND;
    }
    printf("  native %s(", native->name);
    for (uint32_t i = 0; i < call->arg_count; ++i) {
        if ((int)i == native->float_cell) {
            float value;
            uint32_t bits = (uint32_t)call->args[i];
            memcpy(&value, &bits, sizeof(value));
            printf("%s%g", i ? ", " : "", value);
        } else {
            printf("%s0x%llX", i ? ", " : "", (unsigned long long)call->args[i]);
        }
    }
    printf(")\n");
    call->return_count = 0;
    return VISE_OK;
}

static vise_status_t VISE_CALL host_subscribe_event(void *ctx, vise_str_view_t name, vise_event_fn fn,
                                                    void *user, vise_handle_t *out)
{
    (void)ctx;
    (void)user;
    for (int i = 0; i < MAX_EVENTS; ++i) {
        if (!g.event_live[i] && name.len <= VISE_EVENT_MAX_NAME_BYTES) {
            g.events[i] = fn;
            memcpy(g.event_names[i], name.data, name.len);
            g.event_names[i][name.len] = 0;
            g.event_live[i] = 1;
            out->id = 100u + (uint32_t)i;
            out->generation = 1;
            printf("  subscribe_event(%s) -> handle %u\n", g.event_names[i], out->id);
            return VISE_OK;
        }
    }
    return VISE_ERR_OUT_OF_MEMORY;
}

static vise_status_t VISE_CALL host_unsubscribe_event(void *ctx, vise_handle_t handle)
{
    (void)ctx;
    if (handle.id >= 100u && handle.id < 100u + MAX_EVENTS) {
        printf("  unsubscribe_event(%s)\n", g.event_names[handle.id - 100u]);
        g.event_live[handle.id - 100u] = 0;
    }
    return VISE_OK;
}

static vise_status_t VISE_CALL host_register_hud(void *ctx, vise_hud_fn fn, void *user, vise_handle_t *out)
{
    (void)ctx;
    g.hud = fn;
    g.hud_user = user;
    *out = new_handle();
    printf("  register_hud -> handle %u\n", out->id);
    return VISE_OK;
}

static vise_status_t VISE_CALL host_unregister_hud(void *ctx, vise_handle_t handle)
{
    (void)ctx;
    printf("  unregister_hud(%u)\n", handle.id);
    g.hud = NULL;
    return VISE_OK;
}

static void emit(const char *name)
{
    printf("event %s\n", name);
    for (int i = 0; i < MAX_EVENTS; ++i) {
        if (g.event_live[i] && strcmp(g.event_names[i], name) == 0) {
            vise_str_view_t name_view = {name, strlen(name)};
            vise_str_view_t payload = {"{}", 2};
            g.events[i](NULL, name_view, payload);
        }
    }
}

static void VISE_CALL draw_rect(void *ctx, float x, float y, float w, float h, float r, float gr, float b,
                                float a, float rounding)
{
    (void)ctx; (void)r; (void)gr; (void)b; (void)rounding;
    printf("  draw_rect(%.0f, %.0f, %.0f x %.0f, alpha %.2f)\n", x, y, w, h, a);
}

static void VISE_CALL draw_text(void *ctx, float x, float y, vise_str_view_t text, float font_scale, float r,
                                float gr, float b, float a, int32_t align)
{
    (void)ctx; (void)r; (void)gr; (void)b; (void)align;
    g.texts_drawn++;
    printf("  draw_text(%.0f, %.0f, \"%.*s\", scale %.2f, alpha %.2f)\n", x, y, (int)text.len, text.data,
           font_scale, a);
}

static void VISE_CALL measure_text(void *ctx, vise_str_view_t text, float font_scale, float *out_width,
                                   float *out_height)
{
    (void)ctx;
    *out_width = (float)text.len * 9.0f * font_scale;
    *out_height = 20.0f * font_scale;
}

static void render_hud(void)
{
    if (!g.hud)
        return;
    vise_draw_api_v1 draw;
    memset(&draw, 0, sizeof(draw));
    draw.size = sizeof(draw);
    draw.viewport_width = 1920.0f;
    draw.viewport_height = 1080.0f;
    draw.draw_rect = draw_rect;
    draw.draw_text = draw_text;
    draw.measure_text = measure_text;
    g.hud(g.hud_user, &draw);
}

/* ---- A stand-in Kerosene ------------------------------------------------------------ */

enum { ROW_HEADER, ROW_INFO, ROW_TOGGLE, ROW_INT, ROW_TEXT, ROW_ACTION, ROW_LINK };
static const char *const ROW_KINDS[] = {"header", "info", "switch", "number", "text", "button", "link"};

typedef struct sim_row {
    int kind;
    KeroMenu menu;
    char label[KEROSENE_MAX_LABEL + 1];
    char text[KEROSENE_MAX_TEXT + 1]; /* a text row's value */
    int32_t number;                   /* a switch's or a number's value */
    int32_t badge;
    void *user;
    KeroTextFn info;
    KeroToggleFn toggle;
    KeroIntFn number_changed;
    KeroStringFn typed;
    KeroActionFn pressed;
} sim_row;

#define MAX_ROWS 64
static struct {
    sim_row rows[MAX_ROWS];
    int row_count;
    int menu_count;
    KeroEventFn effects_off;
    int context_errors;
} k;

/* Kerosene's context pointer: every call must give it back. */
static int k_context;
static void check_context(void *ctx)
{
    if (ctx != &k_context)
        k.context_errors++;
}

static sim_row *new_row(void *ctx, int kind, KeroMenu menu, const char *label, void *user)
{
    check_context(ctx);
    if (k.row_count >= MAX_ROWS)
        return NULL;
    sim_row *row = &k.rows[k.row_count++];
    memset(row, 0, sizeof(*row));
    row->kind = kind;
    row->menu = menu;
    row->user = user;
    snprintf(row->label, sizeof(row->label), "%s", label ? label : "");
    return row;
}

static KeroItem item_of(const sim_row *row) { return row ? (KeroItem)(row - k.rows) + 1u : 0u; }
static sim_row *row_of(KeroItem item) { return item >= 1u && item <= (KeroItem)k.row_count ? &k.rows[item - 1u] : NULL; }

static sim_row *find_row(const char *label)
{
    for (int i = 0; i < k.row_count; ++i)
        if (strcmp(k.rows[i].label, label) == 0)
            return &k.rows[i];
    printf("  NO ROW \"%s\"\n", label);
    k.context_errors++;
    return NULL;
}

static KeroMenu KEROSENE_CALL k_menu_create(void *ctx, const char *title)
{
    check_context(ctx);
    printf("  menu_create(\"%s\") -> %d\n", title, k.menu_count + 1);
    return (KeroMenu)++k.menu_count;
}

static KeroItem KEROSENE_CALL k_add_action(void *ctx, KeroMenu menu, const char *label, const char *description,
                                           KeroActionFn fn, void *user)
{
    (void)description;
    sim_row *row = new_row(ctx, ROW_ACTION, menu, label, user);
    if (row)
        row->pressed = fn;
    return item_of(row);
}

static KeroItem KEROSENE_CALL k_add_toggle(void *ctx, KeroMenu menu, const char *label, const char *description,
                                           int32_t initial, KeroToggleFn fn, void *user)
{
    (void)description;
    sim_row *row = new_row(ctx, ROW_TOGGLE, menu, label, user);
    if (row) {
        row->number = initial;
        row->toggle = fn;
    }
    return item_of(row);
}

static KeroItem KEROSENE_CALL k_add_int(void *ctx, KeroMenu menu, const char *label, const char *description,
                                        int32_t initial, int32_t min, int32_t max, int32_t step, const char *fmt,
                                        KeroIntFn fn, void *user)
{
    (void)description;
    sim_row *row = new_row(ctx, ROW_INT, menu, label, user);
    if (row) {
        row->number = initial;
        row->number_changed = fn;
        snprintf(row->text, sizeof(row->text), "%d..%d step %d as \"%s\"", (int)min, (int)max, (int)step, fmt);
    }
    return item_of(row);
}

static KeroItem KEROSENE_CALL k_add_link(void *ctx, KeroMenu menu, const char *label, const char *description,
                                         KeroMenu target)
{
    (void)description;
    sim_row *row = new_row(ctx, ROW_LINK, menu, label, NULL);
    if (row)
        row->number = (int32_t)target;
    return item_of(row);
}

static KeroItem KEROSENE_CALL k_add_info(void *ctx, KeroMenu menu, const char *label, const char *description,
                                         KeroTextFn fn, void *user)
{
    (void)description;
    sim_row *row = new_row(ctx, ROW_INFO, menu, label, user);
    if (row)
        row->info = fn;
    return item_of(row);
}

static KeroItem KEROSENE_CALL k_add_header(void *ctx, KeroMenu menu, const char *label)
{
    return item_of(new_row(ctx, ROW_HEADER, menu, label, NULL));
}

static KeroItem KEROSENE_CALL k_add_text_input(void *ctx, KeroMenu menu, const char *label, const char *description,
                                               const char *prompt, const char *initial, KeroStringFn fn, void *user)
{
    (void)description;
    (void)prompt;
    sim_row *row = new_row(ctx, ROW_TEXT, menu, label, user);
    if (row) {
        snprintf(row->text, sizeof(row->text), "%s", initial ? initial : "");
        row->typed = fn;
    }
    return item_of(row);
}

static int32_t KEROSENE_CALL k_item_set_badge(void *ctx, KeroItem item, int32_t badge)
{
    check_context(ctx);
    sim_row *row = row_of(item);
    if (!row)
        return KEROSENE_BAD_HANDLE;
    row->badge = badge;
    return KEROSENE_OK;
}

static int32_t KEROSENE_CALL k_item_set_number(void *ctx, KeroItem item, int32_t value)
{
    check_context(ctx);
    sim_row *row = row_of(item);
    if (!row)
        return KEROSENE_BAD_HANDLE;
    row->number = value;
    return KEROSENE_OK;
}

static int32_t KEROSENE_CALL k_item_set_text(void *ctx, KeroItem item, const char *text)
{
    check_context(ctx);
    sim_row *row = row_of(item);
    if (!row)
        return KEROSENE_BAD_HANDLE;
    snprintf(row->text, sizeof(row->text), "%s", text ? text : "");
    return KEROSENE_OK;
}

static void KEROSENE_CALL k_log(void *ctx, int32_t level, const char *utf8)
{
    check_context(ctx);
    printf("  kerosene log (%d): %s\n", (int)level, utf8);
}

static int32_t KEROSENE_CALL k_subscribe(void *ctx, uint32_t event_type, KeroEventFn fn, void *user)
{
    check_context(ctx);
    (void)user;
    printf("  subscribe(event %u)\n", (unsigned)event_type);
    if (event_type == KEROSENE_EVENT_EFFECTS_OFF)
        k.effects_off = fn;
    return 1;
}

static void print_page(void)
{
    for (int i = 0; i < k.row_count; ++i) {
        const sim_row *row = &k.rows[i];
        printf("  page %u  %-7s %-22s", (unsigned)row->menu, ROW_KINDS[row->kind], row->label);
        if (row->kind == ROW_TOGGLE)
            printf(" %s", row->number ? "on" : "off");
        else if (row->kind == ROW_INT)
            printf(" %d (%s)", (int)row->number, row->text);
        else if (row->kind == ROW_TEXT)
            printf(" \"%s\"", row->text);
        else if (row->kind == ROW_LINK)
            printf(" -> page %d", (int)row->number);
        if (row->badge == KEROSENE_BADGE_EXP)
            printf(" [EXP]");
        printf("\n");
    }
}

/* What a live row shows now. */
static const char *read_info(const char *label)
{
    static char text[256];
    text[0] = 0;
    const sim_row *row = find_row(label);
    if (row && row->info)
        row->info(row->user, text, (uint32_t)sizeof(text));
    return text;
}

/* The player flips a switch, changes a number, or types: Kerosene keeps the value and calls the addon. */
static void use_toggle(const char *label, int32_t on)
{
    sim_row *row = find_row(label);
    if (row && row->toggle) {
        printf("%s: %s\n", label, on ? "on" : "off");
        row->number = on;
        row->toggle(row->user, on);
    }
}

static void use_number(const char *label, int32_t value)
{
    sim_row *row = find_row(label);
    if (row && row->number_changed) {
        printf("%s: %d\n", label, (int)value);
        row->number = value;
        row->number_changed(row->user, value);
    }
}

static void use_text(const char *label, const char *text)
{
    sim_row *row = find_row(label);
    if (row && row->typed) {
        printf("%s: \"%s\"\n", label, text);
        snprintf(row->text, sizeof(row->text), "%s", text);
        row->typed(row->user, text);
    }
}

/* Whether the settings file beside the plugin has a line. */
static int file_has(const char *asi_path, const char *line)
{
    char path[1024];
    snprintf(path, sizeof(path), "%s", asi_path);
    char *slash = strrchr(path, '\\');
    if (!slash)
        slash = strrchr(path, '/');
    snprintf(slash ? slash + 1 : path, sizeof(path) - (size_t)(slash ? slash + 1 - path : 0), "live_leonida_weather.toml");
    FILE *file = fopen(path, "rb");
    if (!file)
        return 0;
    static char text[16384];
    size_t length = fread(text, 1, sizeof(text) - 1, file);
    fclose(file);
    text[length] = 0;
    const char *found = text;
    size_t line_length = strlen(line);
    while ((found = strstr(found, line)) != NULL) {
        int starts = found == text || found[-1] == '\n';
        int ends = found[line_length] == '\n' || found[line_length] == '\r' || found[line_length] == 0;
        if (starts && ends)
            return 1;
        found += line_length;
    }
    return 0;
}

/* Ticks at 20 Hz for `seconds`, or until `*stop_when` is not 0. */
static void run(double seconds, const int *stop_when)
{
    for (int i = 0; i < (int)(seconds * 20.0); ++i) {
        if (g.tick)
            g.tick(g.tick_user, 0.05);
        if (stop_when && *stop_when)
            return;
        Sleep(50);
    }
}

int main(int argc, char **argv)
{
    if (argc < 2) {
        fprintf(stderr, "usage: %s <plugin.asi> [seconds to wait for the weather, default 20]\n", argv[0]);
        return 2;
    }
    double wait_seconds = argc > 2 ? atof(argv[2]) : 20.0;
    setvbuf(stdout, NULL, _IONBF, 0);

    HMODULE module = LoadLibraryA(argv[1]);
    if (!module) {
        fprintf(stderr, "LoadLibrary(%s) failed: error %lu\n", argv[1], GetLastError());
        return 2;
    }
    vise_plugin_entry_fn init = (vise_plugin_entry_fn)(void *)GetProcAddress(module, "vise_plugin_init");
    vise_plugin_shutdown_fn shutdown =
        (vise_plugin_shutdown_fn)(void *)GetProcAddress(module, "vise_plugin_shutdown");
    if (!init || !shutdown) {
        fprintf(stderr, "the plugin has no vise_plugin_init / vise_plugin_shutdown\n");
        return 2;
    }

    vise_host_api_v1 host;
    memset(&host, 0, sizeof(host));
    host.size = sizeof(host);
    host.abi_major = VISE_ABI_MAJOR;
    host.abi_minor = VISE_ABI_MINOR;
    host.log = host_log;
    host.register_tick = host_register_tick;
    host.unregister_tick = host_unregister_tick;
    host.query_capability = host_query_capability;
    host.invoke_native = host_invoke_native;
    host.resolve_native_name = host_resolve_native_name;
    host.subscribe_event = host_subscribe_event;
    host.unsubscribe_event = host_unsubscribe_event;
    host.register_hud = host_register_hud;
    host.unregister_hud = host_unregister_hud;

    vise_plugin_info_v1 info;
    memset(&info, 0, sizeof(info));
    printf("vise_plugin_init\n");
    vise_status_t status = init(&host, &info);
    printf("-> %s; plugin \"%.*s\" %.*s by %.*s, ABI %u.%u, info size %u (expected %u)\n",
           vise_status_name(status), (int)info.name.len, info.name.data, (int)info.version.len,
           info.version.data, (int)info.author.len, info.author.data, (unsigned)info.abi_major,
           (unsigned)info.abi_minor, (unsigned)info.size, (unsigned)sizeof(info));
    if (status != VISE_OK || info.size != sizeof(info))
        return 1;

    printf("ticking until the weather is set (%.0f s at most)\n", wait_seconds);
    run(wait_seconds, &g.native_calls[0]);
    run(1.5, NULL); /* the wind, a step later at most */
    int after_load = g.native_calls[0];
    render_hud();

    emit("mission_started");
    run(2.5, NULL);
    int during_mission = g.native_calls[0];
    emit("mission_ended");
    run(2.5, NULL);
    int after_mission = g.native_calls[0];

    /* ---- Kerosene finds the addon in the same file ---- */
    KeroseneAddonInfoFn addon_info = (KeroseneAddonInfoFn)(void *)GetProcAddress(module, "kerosene_addon_info");
    KeroseneAddonInitFn addon_init = (KeroseneAddonInitFn)(void *)GetProcAddress(module, "kerosene_addon_init");
    KeroseneAddonShutdownFn addon_shutdown =
        (KeroseneAddonShutdownFn)(void *)GetProcAddress(module, "kerosene_addon_shutdown");
    const KeroseneAddonManifestV1 *manifest =
        (const KeroseneAddonManifestV1 *)(void *)GetProcAddress(module, "kerosene_addon_manifest");
    int kerosene_ok = 0;
    if (!addon_info || !addon_init || !addon_shutdown || !manifest) {
        printf("the plugin has no kerosene_addon_info / _init / _shutdown / _manifest\n");
    } else {
        KeroseneAddonInfoV1 addon;
        memset(&addon, 0, sizeof(addon));
        addon.size = sizeof(addon);
        printf("kerosene_addon_info\n");
        int32_t info_result = addon_info(&addon);
        printf("-> %d; id \"%s\", name \"%s\", version \"%s\", addon API %u.%u\n", (int)info_result, addon.id,
               addon.name, addon.version, (unsigned)addon.abi_major, (unsigned)addon.abi_minor);
        int manifest_ok = manifest->magic == KEROSENE_MANIFEST_MAGIC && manifest->size == sizeof(*manifest) &&
                          manifest->abi_major == addon.abi_major && manifest->abi_minor == addon.abi_minor &&
                          strcmp(manifest->id, addon.id) == 0 && strcmp(manifest->name, addon.name) == 0 &&
                          strcmp(manifest->version, addon.version) == 0;
        printf("manifest: %s\n", manifest_ok ? "the same as the info" : "DIFFERENT FROM THE INFO");

        KeroseneApiV1 api;
        memset(&api, 0, sizeof(api));
        api.size = sizeof(api);
        api.abi_major = KEROSENE_ADDON_ABI_MAJOR;
        api.abi_minor = KEROSENE_ADDON_ABI_MINOR;
        api.init_reason = KEROSENE_INIT_FIRST_START;
        api.kerosene_version = "sim";
        api.context = &k_context;
        api.menu_create = k_menu_create;
        api.add_action = k_add_action;
        api.add_toggle = k_add_toggle;
        api.add_int = k_add_int;
        api.add_link = k_add_link;
        api.add_info = k_add_info;
        api.add_header = k_add_header;
        api.add_text_input = k_add_text_input;
        api.item_set_badge = k_item_set_badge;
        api.item_set_toggle = k_item_set_number;
        api.item_set_int = k_item_set_number;
        api.item_set_text = k_item_set_text;
        api.log = k_log;
        api.subscribe = k_subscribe;

        printf("kerosene_addon_init (table of %u bytes)\n", (unsigned)sizeof(api));
        int32_t init_result = addon_init(&api);
        printf("-> %d; %d page(s), %d row(s)\n", (int)init_result, k.menu_count, k.row_count);
        print_page();

        printf("Weather: %s\n", read_info("Weather"));
        printf("Status: %s\n", read_info("Status"));
        int status_ok = strcmp(read_info("Status"), "Following the real weather") == 0;
        const sim_row *wind = find_row("Wind");
        const sim_row *city = find_row("City");
        int values_ok = wind && wind->number == 1 && wind->badge == KEROSENE_BADGE_EXP && city &&
                        strcmp(city->text, "Miami") == 0;

        /* The wind is switched off: a new weather must not bring a wind call any more. */
        int wind_before = g.native_calls[1];
        use_toggle("Wind", 0);
        use_number("Change Time", 10);
        use_text("City", "Tampa");
        printf("waiting for Tampa's weather (requests are 10 s apart)\n");
        int tampa = 0;
        for (int i = 0; i < 25 * 20 && !tampa; ++i) {
            if (g.tick)
                g.tick(g.tick_user, 0.05);
            tampa = strncmp(read_info("Weather"), "Tampa (", 7) == 0; /* "Tampa (United States): ..." */
            Sleep(50);
        }
        run(1.5, NULL);
        printf("Weather: %s\n", read_info("Weather"));
        int wind_after = g.native_calls[1];

        printf("Turn Everything Off\n");
        if (k.effects_off) {
            KeroEventV1 event;
            memset(&event, 0, sizeof(event));
            event.size = sizeof(event);
            event.type = KEROSENE_EVENT_EFFECTS_OFF;
            k.effects_off(NULL, &event);
        }
        const sim_row *enabled = find_row("Enabled");
        int off_ok = enabled && enabled->number == 0 && strcmp(read_info("Status"), "Off") == 0;
        printf("Enabled: %s; Status: %s\n", enabled && enabled->number ? "on" : "off", read_info("Status"));
        run(1.5, NULL); /* the settings file is written a second after the last change */

        int saved = file_has(argv[1], "enabled = false") && file_has(argv[1], "city = \"Tampa\"") &&
                    file_has(argv[1], "sync_wind = false") && file_has(argv[1], "transition_seconds = 10") &&
                    !file_has(argv[1], "latitude = 25.7617");
        printf("settings file: %s\n", saved ? "has the changes" : "DOES NOT HAVE THE CHANGES");

        printf("kerosene_addon_shutdown\n");
        addon_shutdown();

        kerosene_ok = info_result == KEROSENE_OK && manifest_ok && init_result == KEROSENE_OK && k.menu_count == 2 &&
                      status_ok && values_ok && tampa && wind_after == wind_before && off_ok && saved &&
                      k.context_errors == 0;
        printf("Kerosene part: %s (status %d, values %d, Tampa %d, wind calls %d -> %d, off %d, saved %d, errors %d)\n",
               kerosene_ok ? "ok" : "NOT OK", status_ok, values_ok, tampa, wind_before, wind_after, off_ok, saved,
               k.context_errors);
    }

    printf("vise_plugin_shutdown\n");
    shutdown(&host);
    int still_registered = g.tick != NULL || g.hud != NULL;
    for (int i = 0; i < MAX_EVENTS; ++i)
        still_registered |= g.event_live[i];
    BOOL freed = FreeLibrary(module);

    printf("\nSET_WEATHER_TYPE calls: %d after load, %d during the mission, %d after it\n", after_load,
           during_mission, after_mission);
    printf("SET_WIND_SPEED calls: %d; texts drawn: %d; natives outside the list: %d\n", g.native_calls[1],
           g.texts_drawn, g.unknown_natives);
    printf("left registered after shutdown: %s; FreeLibrary: %s\n", still_registered ? "YES" : "nothing",
           freed ? "ok" : "failed");

    int pass = after_load == 1 && during_mission == 1 && after_mission == 2 && g.unknown_natives == 0 &&
               g.texts_drawn == 1 && !still_registered && freed && kerosene_ok;
    printf("%s\n", pass ? "PASS" : "FAIL");
    return pass ? 0 : 1;
}
