#include <interfaces/host.h>

// Symbol discovery only; this definition is never linked into a plugin.
auto Host::get() -> Host * {
    return nullptr;
}
