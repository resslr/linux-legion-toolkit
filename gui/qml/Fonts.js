.pragma library

const SMALLEST = 8

function small(theme) {
    const normal = theme.defaultFont
    if (theme.smallFont.pointSize < normal.pointSize)
        return theme.smallFont
    return Qt.font({ family: normal.family, pointSize: Math.min(normal.pointSize, Math.max(SMALLEST, normal.pointSize - 2)) })
}
