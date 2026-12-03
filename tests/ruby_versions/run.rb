# Runs every reproducer on each Ruby given and writes `results.txt` next to this file, grouping the versions that
# answer alike. Run it with a current Ruby and name every interpreter to compare, that one included:
#
#   ruby tests/ruby_versions/run.rb <ruby> <ruby> ...
#
# `docs/ruby-versions.md` is written from `results.txt`. A full run takes a few minutes.

require "fileutils"
require "tmpdir"

HERE = File.expand_path(__dir__)
TIMEOUT = 60

Interpreter = Struct.new(:path, :version, :banner) do
  def before?(other)
    Gem::Version.new(version) < Gem::Version.new(other)
  end

  # Ruby 1.8 only takes non-ASCII constant names in UTF-8 mode.
  def flags
    before?("1.9") ? ["-Ku"] : []
  end
end

abort "usage: ruby run.rb <ruby>... (every interpreter to compare)" if ARGV.empty?
RUBIES = ARGV.map do |path|
  banner = IO.popen([path, "-v"], &:read).strip
  version = banner[/\Aruby (\d+\.\d+\.\d+)/, 1] or abort("#{path} is not a Ruby interpreter")
  Interpreter.new(path, version, banner)
end.sort_by { |ruby| Gem::Version.new(ruby.version) }
VERSIONS = RUBIES.map(&:version)
WORK = Dir.mktmpdir("ruby-versions")
at_exit { FileUtils.remove_entry(WORK, true) }

# [:ok, :crash or :timeout, what it printed]
def run(ruby, script, *args)
  out = File.join(WORK, "output")
  # A fixed zone keeps the Time probes comparable between machines.
  pid = Process.spawn({ "TZ" => "UTC0" }, ruby.path, *ruby.flags, File.join(HERE, script), *args, [:out, :err] => out)
  deadline = Time.now + TIMEOUT
  loop do
    _, status = Process.wait2(pid, Process::WNOHANG)
    return [status.success? ? :ok : :crash, File.binread(out)] if status
    break if Time.now > deadline
    sleep 0.02
  end
  Process.kill(:KILL, pid)
  Process.wait(pid)
  [:timeout, File.binread(out)]
end

# "ID<TAB>value" lines as a hash; other lines (warnings) are dropped.
def rows(text)
  text.each_line.with_object({}) do |line, found|
    key, value = line.chomp.split("\t", 2)
    found[key] = value if value
  end
end

# One entry per id, listing which versions gave which answer.
def grouped(by_id)
  by_id.map do |id, answers|
    groups = VERSIONS.group_by { |version| answers.fetch(version, "<no output>") }
    next "#{id}  ALL: #{groups.keys[0]}" if groups.size == 1
    "#{id}\n" + groups.map { |answer, versions| "    #{versions.join(', ')}: #{answer}" }.join("\n")
  end
end

# The rows of a script that every Ruby must get through.
def probes(script)
  by_id = {}
  RUBIES.each do |ruby|
    state, text = run(ruby, script)
    abort "#{script} did not finish on #{ruby.version} (#{state}):\n#{text}" unless state == :ok
    rows(text).each { |id, value| (by_id[id] ||= {})[ruby.version] = value }
  end
  grouped(by_id)
end

def isolated(ruby, *args)
  state, text = run(ruby, "isolated.rb", *args.map(&:to_s))
  case state
  when :ok then text.lines.last.to_s.chomp
  when :timeout then "no answer in #{TIMEOUT} s"
  else "the process died"
  end
end

# The deepest nesting that loads, to within 5%.
def depth_limit(ruby, kind)
  low = 100
  high = 2_000_000
  while high - low > low / 20 + 1
    middle = (low + high) / 2
    isolated(ruby, "depth", middle, kind) == "ok" ? low = middle : high = middle
  end
  "loads about #{low} levels; deeper: #{isolated(ruby, 'depth', high, kind)}"
end

def isolated_cases
  by_id = {}
  RUBIES.each do |ruby|
    add = ->(id, value) { (by_id[id] ||= {})[ruby.version] = value }
    %w[array hash string].each { |what| add.call("L06.huge_#{what}", isolated(ruby, "huge", what)) }
    %w[array hash obj].each do |kind|
      [10_000, 100_000].each { |levels| add.call("L12.depth_#{kind}_#{levels}", isolated(ruby, "depth", levels, kind)) }
      add.call("L12.limit_#{kind}", depth_limit(ruby, kind))
    end
    add.call("D45.order_fresh", isolated(ruby, "order"))
    add.call("D45.order_after_other_symbols", isolated(ruby, "order", "interned"))
  end
  grouped(by_id)
end

# Only Rubies before 2.0 can have written a tail; the newest one given reads them all.
def float_tails
  RUBIES.select { |ruby| ruby.before?("2.0") }.map do |writer|
    file = File.join(WORK, "floats-#{writer.version}.bin")
    run(writer, "float_tails.rb", "write", file)
    state, text = run(RUBIES.last, "float_tails.rb", "read", file)
    "D33.tails written by #{writer.version}, read by #{RUBIES.last.version}: #{state == :ok ? text.strip : state}"
  end
end

# Every version loads what every version dumped; only failures and changed values are listed.
def cross
  written = {}
  RUBIES.each do |writer|
    state, text = run(writer, "cross_dump.rb", File.join(WORK, writer.version))
    abort "cross_dump.rb did not finish on #{writer.version}:\n#{text}" unless state == :ok
    written[writer.version] = rows(text).reject { |_, value| value.start_with?("DUMPFAIL") }
  end

  # name => outcome => writer => readers
  found = {}
  RUBIES.each do |writer|
    RUBIES.each do |reader|
      _, text = run(reader, "cross_load.rb", File.join(WORK, writer.version))
      loaded = rows(text)
      written[writer.version].each do |name, original|
        got = loaded.fetch(name, "!<no output>")
        outcome = got
        unless got.start_with?("!", "?")
          # Ruby 1.8 has no encodings, so they are not compared with it.
          if writer.before?("1.9") || reader.before?("1.9")
            original = original.gsub(%r{/[A-Za-z0-9_-]+}, "")
            got = got.gsub(%r{/[A-Za-z0-9_-]+}, "")
          end
          next if original == got
          outcome = "loads as #{got}, was #{original}"
        end
        (((found[name] ||= {})[outcome] ||= {})[writer.version] ||= []) << reader.version
      end
    end
  end

  lines = found.map do |name, outcomes|
    "#{name}\n" + outcomes.map do |outcome, writers|
      by_readers = writers.keys.group_by { |writer| writers[writer] }
      "    #{outcome}\n" + by_readers.map do |readers, same|
        "        written by #{same.join(', ')} -> read by #{readers.join(', ')}"
      end.join("\n")
    end.join("\n")
  end
  unchanged = written.values.flat_map(&:keys).uniq - found.keys
  lines << "Loads unchanged everywhere: #{unchanged.sort.join(' ')}"
end

sections = [
  ["Interpreters", RUBIES.map(&:banner)],
  ["Probes (probe.rb)", probes("probe.rb")],
  ["Which objects can be dumped (classes.rb)", probes("classes.rb")],
  ["One process each (isolated.rb); depth limits depend on the build's stack size", isolated_cases],
  ["Float mantissa tails (float_tails.rb)", float_tails],
  ["Loading across versions (cross_dump.rb, cross_load.rb)", cross]
]
File.binwrite(File.join(HERE, "results.txt"),
              sections.map { |title, lines| "== #{title}\n#{lines.join("\n")}\n" }.join("\n"))
puts "wrote #{File.join(HERE, 'results.txt')}"
