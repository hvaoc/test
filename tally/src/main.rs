fn main() {
    // A phone's app is the library, started by the kit's host.
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    tally::run();
}
