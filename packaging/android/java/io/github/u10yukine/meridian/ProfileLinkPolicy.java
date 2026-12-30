package io.github.u10yukine.meridian;

// Transport sanity check only. Rust revalidates the decoded schema and canonical bytes.
final class ProfileLinkPolicy {
    private static final String PREFIX = "https://playmeridian.dev/share/p/";
    static boolean validUrl(String value) {
        if (value == null || !value.startsWith(PREFIX)
                || value.length() <= PREFIX.length() || value.length() > PREFIX.length() + 683)
            return false;
        for (int i = PREFIX.length(); i < value.length(); ++i) {
            char c = value.charAt(i);
            if (!(c >= 'A' && c <= 'Z' || c >= 'a' && c <= 'z'
                    || c >= '0' && c <= '9' || c == '_' || c == '-')) return false;
        }
        return true;
    }

    // Generated outgoing rich links are browser-only. Incoming Android
    // links still require the original strict /share/p/ route.
    static boolean validOutgoingUrl(String value) {
        if (validUrl(value)) return true;
        String rich = "https://playmeridian.dev/share/c/";
        if (value == null || !value.startsWith(rich)) return false;
        int split = rich.length() + 22;
        if (value.length() <= split + 1 || value.charAt(split) != '/') return false;
        for (int i = rich.length(); i < split; i++) {
            char c = value.charAt(i);
            if (!(c >= 'A' && c <= 'Z' || c >= 'a' && c <= 'z'
                    || c >= '0' && c <= '9' || c == '_' || c == '-')) return false;
        }
        return validUrl(PREFIX + value.substring(split + 1));
    }

    // Facebook's link preview comes from the shared URL. Don't prepare a user message for it.
    // Copy Link likewise writes only the URL; Discord and the generic chooser get both.
    static String payload(String url, String caption, int destination) {
        return destination == 2 || destination == 3 ? url : caption + "\n" + url;
    }

    // Image shares must keep the URL even for Facebook. Apps can still omit
    // EXTRA_TEXT when composing; the sheet retains an explicit Copy Link fallback.
    static String artworkPayload(String url, String caption, int destination) {
        return destination == 3 || caption.isEmpty() ? url : caption + "\n" + url;
    }

    private ProfileLinkPolicy() {}
}
