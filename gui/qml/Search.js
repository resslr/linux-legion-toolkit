.pragma library

const NAME_STARTS = 0
const WORD_STARTS = 1
const NAME_CONTAINS = 2
const ONLY_EXPLAINED = 3
const AFTER_ALL_POSSIBLE = 4

function simple(text) {
    return (text ?? "").toLowerCase().replace(/[-_]/g, "")
}

function wordsOf(text) {
    return simple(text).split(/\s+/).filter(word => word.length > 0)
}

function rank(entry, words) {
    const name = simple(entry.name)
    if (name.startsWith(words.join(" ")))
        return NAME_STARTS
    if (!words.every(word => name.includes(word)))
        return ONLY_EXPLAINED
    const parts = name.split(/\s+/)
    return words.every(word => parts.some(part => part.startsWith(word))) ? WORD_STARTS : NAME_CONTAINS
}

function matching(entries, text) {
    const words = wordsOf(text)
    if (words.length === 0)
        return entries
    return entries
        .filter(entry => {
            const searched = simple([entry.name, entry.about, entry.group].join(" "))
            return words.every(word => searched.includes(word))
        })
        .map((entry, place) => ({ entry: entry, place: place, rank: rank(entry, words) + (entry.blocked ? AFTER_ALL_POSSIBLE : 0) }))
        .sort((a, b) => a.rank - b.rank || a.place - b.place)
        .map(found => found.entry)
}
