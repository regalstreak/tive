# Called by name from Rust.
-keep class app.tive.Native { *; }
-keep interface app.tive.Native$Listener { *; }
-keep class * implements app.tive.Native$Listener { *; }
