-- MD_Player 가 만드는 파일: 미리 알아낸 YouTube 주소로 바로 연다
local file = mp.get_opt("md_prefetch-file")
local used, entry = nil, nil

local function split(s, sep)
    local t = {}
    for part in (s .. sep):gmatch("(.-)" .. sep) do t[#t + 1] = part end
    return t
end

local function find(url)
    local f = file and io.open(file, "r")
    if not f then return nil end
    local key = mp.get_property_native("user-data/md_prefetch_key", "")
    local found
    for line in f:lines() do
        local e = split(line, "\t")
        if e[1] == url and (tonumber(e[2]) or 0) > os.time() + 60 and e[3] == key then
            found = e
            break
        end
    end
    f:close()
    return found
end

-- ytdl_hook(우선순위 10)보다 먼저 실행한다
mp.add_hook("on_load", 5, function()
    used, entry = nil, nil
    mp.set_property("user-data/md_prefetch_used", "no")
    local url = mp.get_property("stream-open-filename", "")
    local e = find(url)
    if not e then return end
    used, entry = url, e
    mp.set_property("user-data/md_prefetch_used", "yes")
    if e[5] ~= "" then mp.set_property_native("file-local-options/audio-files", { e[5] }) end
    if e[6] ~= "" then mp.set_property("file-local-options/user-agent", e[6]) end
    if e[7] ~= "" then mp.set_property("file-local-options/referrer", e[7]) end
    if e[8] ~= "" then mp.set_property("file-local-options/force-media-title", e[8]) end
    mp.set_property("stream-open-filename", e[4])
end)

-- 저장한 주소가 열리지 않으면 원래 주소로 되돌려 yt-dlp 가 다시 알아내게 한다
mp.add_hook("on_load_fail", 5, function()
    if not used then return end
    mp.set_property("user-data/md_prefetch_used", "no")
    mp.set_property_native("file-local-options/audio-files", {})
    mp.set_property("file-local-options/force-media-title", "")
    mp.set_property("stream-open-filename", "ytdl://" .. used)
    used, entry = nil, nil
end)

mp.add_hook("on_preloaded", 5, function()
    if not entry or entry[9] == "" then return end
    local list = {}
    for _, c in ipairs(split(entry[9], "\30")) do
        local p = split(c, "\31")
        list[#list + 1] = { time = tonumber(p[1]), title = p[2] }
    end
    mp.set_property_native("chapter-list", list)
end)

mp.register_event("file-loaded", function()
    if not entry then return end
    for i = 10, #entry do
        local p = split(entry[i], "\31")
        mp.commandv("sub-add", p[2], "auto", p[1], p[1])
    end
end)
