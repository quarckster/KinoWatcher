// C wrapper over LG's C++ StarfishMediaAPIs (libplayerAPIs.so), so Rust can
// call it. Modelled on ss4s's StarfishMediaAPIs_C (mariotaku/ss4s, MIT).
// Build with _GLIBCXX_USE_CXX11_ABI matching the TV's libplayerAPIs (build.rs).

#include <StarfishMediaAPIs.h>
#include <cstring>
#include <string>

extern "C" bool _ZN17StarfishMediaAPIs10setHdrInfoEPKc(StarfishMediaAPIs *api, const char *message) __attribute__((weak));

typedef void (*sf_callback)(int type, int64_t num, const char *str, void *data);

extern "C" {

StarfishMediaAPIs *sf_create(const char *uid) {
    return new StarfishMediaAPIs(uid);
}

void sf_destroy(StarfishMediaAPIs *api) {
    delete api;
}

const char *sf_media_id(StarfishMediaAPIs *api) {
    return api->getMediaID();
}

bool sf_load(StarfishMediaAPIs *api, const char *payload, sf_callback cb, void *data) {
    return api->Load(payload, cb, data);
}

/** Feed one buffer (payload JSON); copies the reply ("Ok", "BufferFull", …) into `out`. */
size_t sf_feed(StarfishMediaAPIs *api, const char *payload, char *out, size_t len) {
    std::string r = api->Feed(payload);
    size_t n = r.copy(out, len - 1, 0);
    out[n] = '\0';
    return n;
}

bool sf_play(StarfishMediaAPIs *api) { return api->Play(); }
bool sf_pause(StarfishMediaAPIs *api) { return api->Pause(); }
bool sf_push_eos(StarfishMediaAPIs *api) { return api->pushEOS(); }
bool sf_unload(StarfishMediaAPIs *api) { return api->Unload(); }
bool sf_seek(StarfishMediaAPIs *api, const char *millis) { return api->Seek(millis); }
bool sf_flush(StarfishMediaAPIs *api) { return api->flush(); }
bool sf_notify_foreground(StarfishMediaAPIs *api) { return api->notifyForeground(); }
int64_t sf_current_playtime(StarfishMediaAPIs *api) { return api->getCurrentPlaytime(); }

bool sf_set_hdr_info(StarfishMediaAPIs *api, const char *message) {
    if (_ZN17StarfishMediaAPIs10setHdrInfoEPKc == nullptr) return false;
    return _ZN17StarfishMediaAPIs10setHdrInfoEPKc(api, message);
}

}
