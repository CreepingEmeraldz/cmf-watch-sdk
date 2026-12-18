//! A small word list for suggestions, roughly most common first. Short on purpose: the whole app is 128 KiB.

const WORDS: &[&str] = &[
    "the", "to", "and", "you", "that", "it", "of", "for", "in", "is", "on", "I", "I'm", "I'll", "I've", "my", "have",
    "with", "this", "be", "not", "are", "was", "but", "at", "so", "we", "just", "can", "me", "your", "do", "what",
    "if", "all", "out", "up", "no", "now", "yes", "ok", "okay", "thanks", "thank", "please", "sorry", "sure", "great",
    "good", "nice", "cool", "love", "like", "got", "get", "going", "gonna", "want", "need", "know", "think", "see",
    "come", "coming", "home", "work", "school", "later", "soon", "tonight", "today", "tomorrow", "yeah", "yep",
    "nope", "maybe", "here", "there", "where", "when", "why", "how", "who", "which", "will", "would", "could",
    "should", "can't", "don't", "didn't", "won't", "doesn't", "isn't", "it's", "that's", "what's", "let", "let's",
    "back", "bit", "minute", "minutes", "hour", "hours", "wait", "waiting", "call", "text", "message", "send",
    "sent", "grab", "grabbing", "bring", "buy", "milk", "bread", "food", "eat", "dinner", "lunch", "breakfast",
    "car", "bus", "train", "late", "early", "ready", "done", "busy", "free", "tired", "hungry", "happy", "haha",
    "lol", "really", "very", "much", "more", "some", "any", "again", "also", "too", "still", "then", "than",
    "about", "after", "before", "from", "they", "them", "their", "he", "she", "her", "his", "him", "our", "us",
    "were", "been", "being", "had", "has", "did", "does", "make", "made", "take", "took", "give", "gave", "tell",
    "told", "ask", "said", "say", "look", "find", "found", "try", "use", "feel", "mean", "keep", "start", "stop",
    "help", "play", "game", "party", "friend", "friends", "mum", "dad", "brother", "sister", "morning", "night",
    "evening", "weekend", "week", "year", "time", "day", "thing", "things", "people", "way", "well", "right",
    "awesome", "amazing", "perfect", "fine", "hello", "hey", "hi", "bye", "goodnight", "congrats", "birthday",
    "pick", "pickup", "meet", "meeting", "outside", "inside", "street", "address", "location", "number", "name",
    "money", "pay", "paid", "tickets", "movie", "music", "song", "video", "photo", "picture", "link", "email",
    "check", "checking", "remind", "remember", "forgot", "forget", "though", "because", "through", "thought",
    "anything", "everything", "something", "nothing", "someone", "everyone", "whatever", "already", "always",
    "never", "going", "leaving", "left", "arrive", "arrived", "walking", "driving", "running", "over", "under",
];

/// Words that start with `prefix` (any case), most common first, not counting `prefix` itself. Returns how many.
pub fn matching(prefix: &str, out: &mut [&'static str; 3]) -> usize {
    let p = prefix.as_bytes();
    let mut n = 0;
    for &w in WORDS {
        if w.len() > p.len() && w.as_bytes()[..p.len()].eq_ignore_ascii_case(p) {
            out[n] = w;
            n += 1;
            if n == 3 {
                break;
            }
        }
    }
    n
}

/// What to offer before a word is started.
pub fn starters(sentence_start: bool, out: &mut [&'static str; 3]) -> usize {
    *out = if sentence_start { ["yes", "ok", "thanks"] } else { ["I", "the", "and"] };
    3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_by_prefix_in_list_order() {
        let mut out = [""; 3];
        assert_eq!(matching("no", &mut out), 3);
        assert_eq!(out, ["not", "now", "nope"]);
        assert_eq!(matching("NO", &mut out), 3);
        assert_eq!(matching("zzz", &mut out), 0);
    }

    #[test]
    fn the_word_itself_is_not_offered() {
        let mut out = [""; 3];
        let n = matching("the", &mut out);
        assert!(out[..n].iter().all(|w| *w != "the"));
    }

    #[test]
    fn words_are_printable_ascii() {
        for w in WORDS {
            assert!(w.bytes().all(|b| (32..=126).contains(&b)) && w.len() <= 24, "{w}");
        }
    }
}
