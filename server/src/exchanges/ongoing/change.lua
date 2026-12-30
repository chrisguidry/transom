-- Starts, updates, or ends an ongoing exchange, in one step, so that
-- replicas racing on one key leave one exchange per episode and each
-- revision is written and announced once. `script.rs` says what each
-- argument is. Every key is under the store's prefix, ARGV[1].
--
-- Answers `{outcome, items...}`: `created`, `updated`, or `ended`, with the
-- announcements it queued; `ignored` for a send that belongs to an earlier
-- episode; `renewed` for a lease that a later send moved; and `stale` when
-- the exchange is not what the caller read, or an earlier send had the
-- same idempotency key, so it reads again.

local prefix, mode, id = ARGV[1], ARGV[2], ARGV[3]
local expected = ARGV[4]
local now = tonumber(ARGV[5])
local message, deadline, until_time, started = ARGV[6], ARGV[7], ARGV[8], ARGV[9]
local urgency = tonumber(ARGV[10])
local question = ARGV[11] == '1'
local actor, ended_by = ARGV[12], ARGV[13]
local kept = tonumber(ARGV[14])
local index = ARGV[15]
local sender, recipient = ARGV[16], ARGV[17]
local opening, keyed, repeats_after = ARGV[18], ARGV[19], ARGV[20]
local attaching = ARGV[21] == '1'
local once, once_kept = ARGV[22], ARGV[23]
local URGENT = 4

local exchange = prefix .. 'exchange:' .. id

local function field(name)
    return redis.call('HGET', exchange, name)
end

-- Queues an announcement of `target`'s `revision` for the queue worker,
-- which builds every push and webhook from the exchange as stored.
local function announce(target, revision, kind)
    local item = target .. ':' .. revision .. ':' .. kind
    redis.call('HSET', prefix .. 'announcement:' .. item, 'actor', actor)
    redis.call('ZADD', prefix .. 'announcements', 'NX', now, item)
    return item
end

local function publish(state)
    redis.call('PUBLISH', prefix .. 'events:exchange:' .. id, state)
    redis.call('PUBLISH', prefix .. 'events:identity:' .. sender, id)
    redis.call('PUBLISH', prefix .. 'events:identity:' .. recipient, id)
end

-- Schedules the urgent repeats from now, or cancels them.
local function repeats(schedule)
    local n = 0
    for after in string.gmatch(repeats_after, '%d+') do
        n = n + 1
        local item = id .. ':' .. n
        if schedule then
            redis.call('ZADD', prefix .. 'repeats', now + tonumber(after), item)
        else
            redis.call('ZREM', prefix .. 'repeats', item)
        end
    end
end

-- Marks the exchange unread for every recipient but its sender, and tells
-- each one's feeds.
local function unread()
    local readers = redis.call('SMEMBERS', prefix .. 'members:' .. recipient)
    readers[#readers + 1] = recipient
    for _, reader in ipairs(readers) do
        if reader ~= sender and redis.call('SREM', prefix .. 'read:' .. reader, id) == 1 then
            redis.call('PUBLISH', prefix .. 'events:identity:' .. reader, id)
        end
    end
end

-- Replaces the attachments with the revision's own, given as name and
-- bytes after the fixed arguments.
local function attach()
    if not attaching then
        return
    end
    local attachments = prefix .. 'attachments:' .. id
    redis.call('DEL', attachments)
    for i = 24, #ARGV, 2 do
        redis.call('HSET', attachments, ARGV[i], ARGV[i + 1])
    end
end

-- Records what this send did under its idempotency key.
local function did(kind)
    if once ~= '' then
        redis.call('SET', prefix .. once, kind .. ':' .. id, 'PX', once_kept)
    end
end

if once ~= '' and redis.call('EXISTS', prefix .. once) == 1 then
    return {'stale'}
end

if mode == 'start' then
    if index ~= '' then
        -- An index names its open or held episode; one that names an
        -- exchange withdrawn or declined since names nothing that lasts.
        local current = redis.call('HGET', prefix .. index, 'id')
        local current_state = current
            and redis.call('HGET', prefix .. 'exchange:' .. current, 'state')
        if current_state == 'open' or current_state == 'pending' then
            return {'stale'}
        end
        local last = redis.call('HGET', prefix .. index, 'last_ended_started')
        if started ~= '' and last and tonumber(started) <= tonumber(last) then
            did('ignored')
            return {'ignored'}
        end
    end
    local items = {}
    if keyed ~= '' and opening == 'open' then
        local earlier = redis.call('GET', prefix .. keyed)
        local earlier_key = earlier and prefix .. 'exchange:' .. earlier
        if earlier and redis.call('HGET', earlier_key, 'state') == 'open' then
            redis.call('HSET', earlier_key, 'state', 'replaced')
            redis.call('ZREM', prefix .. 'expiries', earlier)
            redis.call('HSET', exchange, 'replaces', earlier)
            items[#items + 1] = announce(earlier, 1, 'replaced')
        end
    end
    redis.call('HSET', exchange,
        'sender', sender, 'recipient', recipient, 'state', opening,
        'message', message, 'created', now, 'expires', deadline,
        'ongoing', 1, 'started', started ~= '' and started or now,
        'updated', now, 'revision', 1, 'alerted', 1, 'alerted_at', now,
        'sounded_urgency', urgency)
    if until_time ~= '' then
        redis.call('HSET', exchange, 'until', until_time)
    end
    if index ~= '' then
        redis.call('HSET', exchange, 'ongoing_index', index)
        redis.call('HSET', prefix .. index, 'id', id)
    end
    redis.call('ZADD', prefix .. 'sent:' .. sender, now, id)
    redis.call('ZADD', prefix .. 'received:' .. recipient, now, id)
    redis.call('ZADD', prefix .. 'expiries', deadline, id)
    attach()
    if opening == 'open' then
        if urgency >= URGENT then
            repeats(true)
        end
        table.insert(items, 1, announce(id, 1, 'start'))
    else
        redis.call('RPUSH', prefix .. 'held:' .. recipient .. ':' .. sender, id)
        table.insert(items, 1, announce(id, 1, 'held'))
    end
    publish(opening)
    did('started')
    return {'created', unpack(items)}
end

if mode == 'deadline' then
    local due = redis.call('ZSCORE', prefix .. 'expiries', id)
    if not due or tonumber(due) > now then
        return {'renewed'}
    end
end
local state = field('state')
if field('ongoing') ~= '1' or (state ~= 'open' and state ~= 'pending') then
    return {'stale'}
end
sender, recipient = field('sender'), field('recipient')
index = field('ongoing_index') or ''
if mode ~= 'deadline' then
    if expected ~= '' and field('revision') ~= expected then
        return {'stale'}
    end
    if started ~= '' and tonumber(started) < tonumber(field('started')) then
        did('ignored')
        return {'ignored'}
    end
end

local revision = redis.call('HINCRBY', exchange, 'revision', 1)
if message ~= '' then
    redis.call('HSET', exchange, 'message', message)
end
attach()
redis.call('HSET', exchange, 'updated', now)

if mode == 'update' then
    redis.call('HSET', exchange, 'expires', deadline)
    redis.call('ZADD', prefix .. 'expiries', deadline, id)
    if until_time ~= '' then
        redis.call('HSET', exchange, 'until', until_time)
    else
        redis.call('HDEL', exchange, 'until')
    end
    -- A question asks again at each revision, so a silence that ran out
    -- can be renewed.
    local unread_answer = false
    if question then
        unread_answer = field('news')
            and redis.call('SISMEMBER', prefix .. 'read:' .. sender, id) == 0
        redis.call('HDEL', exchange, 'reply', 'reply_revision', 'news')
    end
    local kind = 'quiet'
    if urgency > tonumber(field('sounded_urgency') or '0') then
        kind = 'sounding'
        redis.call('HSET', exchange,
            'sounded_urgency', urgency, 'alerted', revision, 'alerted_at', now)
        if state == 'open' then
            unread()
            if urgency >= URGENT then
                repeats(true)
            end
        end
    end
    if urgency < URGENT then
        repeats(false)
    end
    local item = announce(id, revision, kind)
    publish(state)
    did('updated')
    if unread_answer then
        return {'updated', item, announce(id, revision, 'unanswered')}
    end
    return {'updated', item}
end

redis.call('HSET', exchange, 'state', 'ended', 'ended', now, 'ended_by', ended_by)
if state == 'pending' then
    redis.call('HSET', exchange, 'held', 1)
end
redis.call('ZREM', prefix .. 'expiries', id)
repeats(false)
redis.call('ZADD', prefix .. 'deletions', now + kept, id)
if index ~= '' then
    redis.call('HDEL', prefix .. index, 'id')
    redis.call('HSET', prefix .. index, 'last_ended_started', field('started'))
end
local item = announce(id, revision, 'end')
publish('ended')
did('ended')
return {'ended', item}
