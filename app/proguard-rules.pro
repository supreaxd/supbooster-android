# Keep native entry points and JNI methods.
-keepclasseswithmembers class * {
    native <methods>;
}
