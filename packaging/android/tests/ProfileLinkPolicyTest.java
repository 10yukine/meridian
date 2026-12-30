package io.github.u10yukine.meridian;

/** Run with javac -d <dir> ProfileLinkPolicy.java ProfileLinkPolicyTest.java, then java -cp <dir>. */
public final class ProfileLinkPolicyTest {
    public static void main(String[] args) {
        String good = "https://playmeridian.dev/share/p/ab_CD-890";
        if (!ProfileLinkPolicy.validUrl(good)) throw new AssertionError("canonical transport");
        String caption = "See my Meridian profile";
        if (!good.equals(ProfileLinkPolicy.payload(good, caption, 2)))
            throw new AssertionError("Copy Link must copy only the URL");
        if (!good.equals(ProfileLinkPolicy.payload(good, caption, 3)))
            throw new AssertionError("Facebook must receive only the URL");
        for (int destination : new int[] {0, 1}) {
            if (!(caption + "\n" + good).equals(ProfileLinkPolicy.payload(good, caption, destination)))
                throw new AssertionError("Discord/More need the caption and URL");
        }
        if (!good.equals(ProfileLinkPolicy.artworkPayload(good, caption, 3)))
            throw new AssertionError("Facebook image handoff must retain the URL");
        for (int destination : new int[] {0, 1}) {
            if (!(caption + "\n" + good).equals(ProfileLinkPolicy.artworkPayload(good, caption, destination)))
                throw new AssertionError("Discord/More image handoff needs caption and URL");
        }
        if (!good.equals(ProfileLinkPolicy.artworkPayload(good, "", 1)))
            throw new AssertionError("an empty caption must not suppress the URL");

        String rich = "https://playmeridian.dev/share/c/Abcdefghijklmnopqrstuv/ab_CD-890";
        if (!ProfileLinkPolicy.validOutgoingUrl(rich) || ProfileLinkPolicy.validUrl(rich))
            throw new AssertionError("rich URL should pass outgoing only");
        if (!ProfileLinkPolicy.validOutgoingUrl(good))
            throw new AssertionError("canonical fallback must still pass");
        for (int destination : new int[] {0, 1, 5}) {
            for (String url : new String[] {good, rich}) {
                if (!(caption + "\n" + url).equals(ProfileLinkPolicy.artworkPayload(url, caption, destination)))
                    throw new AssertionError("artwork recipients, including Messenger, need caption and URL");
            }
        }
        if (!rich.equals(ProfileLinkPolicy.payload(rich, caption, 2)))
            throw new AssertionError("Copy Link uses only the rich URL when enabled");
        for (String bad : new String[] {rich + "?", rich + "/extra", rich + "#fragment",
                rich.replace("Abcdefghijklmnopqrstuv", "short"),
                rich.replace("Abcdefghijklmnopqrstuv", "Abcdefghijklmnopqrstu%")}) {
            if (ProfileLinkPolicy.validOutgoingUrl(bad))
                throw new AssertionError("accepted malformed rich URL");
        }
        for (String bad : new String[] {null, "", good + "=", good + "?q=x", good + "#x",
                good + "/foo", good + "%61", good.replace("https:", "http:"),
                good.replace(".dev/", ".dev:443/"), good.replace(".dev/", ".dev.evil/"),
                good.replace("playmeridian.dev", "evil.example@playmeridian.dev"),
                good + new String(new char[684]).replace('\0', 'x')}) {
            if (ProfileLinkPolicy.validUrl(bad)) throw new AssertionError("accepted malformed link");
        }
    }
}
