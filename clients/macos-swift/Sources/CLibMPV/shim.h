#pragma once

#if __has_include(<mpv/client.h>)
#include <mpv/client.h>
#include <mpv/render.h>
#include <mpv/render_gl.h>
#elif __has_include("/opt/homebrew/include/mpv/client.h")
#include "/opt/homebrew/include/mpv/client.h"
#include "/opt/homebrew/include/mpv/render.h"
#include "/opt/homebrew/include/mpv/render_gl.h"
#else
#include "/usr/local/include/mpv/client.h"
#include "/usr/local/include/mpv/render.h"
#include "/usr/local/include/mpv/render_gl.h"
#endif
