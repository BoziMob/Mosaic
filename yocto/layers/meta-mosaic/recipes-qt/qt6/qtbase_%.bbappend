# meta-qt6 enables LTO automatically for -Os builds. GCC's fat LTO objects
# retain the build directory in .debug_line_str despite the prefix maps,
# causing buildpaths QA failures in qtbase-staticdev. Keep -Os and debug info.
PACKAGECONFIG:remove:class-target = "ltcg"
