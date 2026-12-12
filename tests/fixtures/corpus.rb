# Judges the cases of the `ruby_corpus` test (tests/ruby_corpus.rs), read one JSON object per line from the file named
# by the first argument. Prints one line per case:
#
#   OK <id> <hex>      what Ruby loaded, as Marshal.dump writes it
#   SKIP <id> <why>    what Ruby cannot judge: a regexp it cannot compile, a class name it already uses otherwise,
#                      what depends on a class the stand-ins cannot be, or a dump Ruby does not read back itself
#   FAIL <id> <what>
#
# A case is {"id", "defs", "out", "orig"}. `defs` lists the classes and modules its streams name, as
# [name, kind, extra]: each gets a stand-in before the case, removed after it. `out` is marshal-rs's dump, which Ruby
# must load. `orig`, if present, is the input `load_as` for 4.0 accepted: Ruby must load it too, and both must mean the
# same, that is, Marshal.dump must write the same bytes for both.
#
#   ruby corpus.rb <cases>

require "json"

def bytes(hex) = [hex].pack("H*")

def hex(data) = data.unpack1("H*")

# An error message on one printable line. It can be in any encoding: a RegexpError quotes its pattern.
def line(error) = "#{error.class}: ".b.concat(error.message.b).gsub(/[^\x20-\x7e]/n, "?")[0, 300]

def stand_in(kind, extra)
  case kind
  when "object", "class" then Class.new
  when "module", "any" then Module.new
  when "struct" then Struct.new(*extra.map { |member| bytes(member).to_sym })
  when "user_class" then Class.new(Object.const_get(extra))
  when "user_defined"
    Class.new do
      def self._load(data)
        allocate.tap { |object| object.instance_variable_set(:@data, data) }
      end

      def _dump(_level)
        @data
      end
    end
  when "user_marshal"
    Class.new do
      def marshal_load(data)
        @data = data
      end

      def marshal_dump
        @data
      end
    end
  end
end

# Whether Ruby's own `constant` can stand where the stream names a `kind`.
def fits?(constant, kind, extra)
  case kind
  when "class" then constant.is_a?(Class)
  when "module" then constant.instance_of?(Module)
  when "any" then constant.is_a?(Module)
  when "user_class" then constant.is_a?(Class) && constant <= Object.const_get(extra)
  else false
  end
end

# Defines the constant path `name`, with modules for the namespaces that do not exist. Records what it adds in
# `added`; returns why the case cannot run, or nil.
def define(name, kind, extra, added)
  *outer, last = name.split("::")
  owner = Object
  outer.each do |segment|
    unless owner.const_defined?(segment, false)
      owner.const_set(segment, Module.new)
      added << [owner, segment]
    end
    owner = owner.const_get(segment, false)
    return "#{name} is inside #{owner.inspect}" unless owner.is_a?(Module)
  end
  if owner.const_defined?(last, false)
    constant = owner.const_get(last, false)
    return fits?(constant, kind, extra) ? nil : "#{name} is Ruby's own #{constant.inspect}"
  end
  owner.const_set(last, stand_in(kind, extra))
  added << [owner, last]
  nil
end

# Loads `data`, or says why Ruby cannot judge it: a regexp it cannot compile, nesting too deep for it, or what
# depends on the classes: a name the stream uses where marshal-rs keeps none (the value of an `encoding` instance
# variable), or a stand-in where Ruby wants a String, which a real class could be with `to_str`.
def load(data, names)
  [Marshal.load(data), nil]
rescue RegexpError, SystemStackError => error
  [nil, "Ruby cannot judge it: #{line(error)}"]
rescue ArgumentError => error
  raise unless error.message.start_with?("undefined class/module ")
  [nil, "a class marshal-rs keeps no name of: #{line(error)}"]
rescue TypeError => error
  raise unless names.include?(error.message[/\Ano implicit conversion of (\S+) into String\z/, 1])
  [nil, "a stand-in where Ruby wants a String: #{line(error)}"]
end

# Marshal.dump of `value`, if Ruby reads it back to the same bytes. With instance variables whose names have no `@`,
# Ruby can write more than it reads back.
def dump(value)
  data = Marshal.dump(value)
  data if Marshal.dump(Marshal.load(data)) == data
rescue Exception
  nil
end

def judge(id, orig, out, names)
  if orig
    original, skip = begin
      load(bytes(orig), names)
    rescue Exception => error
      return "FAIL #{id} load_as for 4.0 accepts the input, Ruby refuses it: #{line(error)}"
    end
    return "SKIP #{id} #{skip}" if skip
  end
  ours, skip = begin
    load(bytes(out), names)
  rescue Exception => error
    return "FAIL #{id} Ruby refuses marshal-rs's dump: #{line(error)}"
  end
  return "SKIP #{id} #{skip}" if skip

  written = dump(ours)
  if orig
    expected = dump(original)
    return "SKIP #{id} Ruby cannot dump the input, or read its dump back" if expected.nil?
    if written != expected
      return "FAIL #{id} Ruby reads marshal-rs's dump as something else: input #{hex(expected)} dump #{hex(written || "")}"
    end
  elsif written.nil?
    return "SKIP #{id} Ruby cannot dump what it loaded, or read its dump back"
  end
  "OK #{id} #{hex(written)}"
end

File.foreach(ARGV[0] || abort("usage: ruby corpus.rb <cases>")) do |text|
  test_case = JSON.parse(text)
  id = test_case["id"]
  added = []
  begin
    # Namespaces before what they hold.
    problem = test_case["defs"].sort_by { |name, _| name.count(":") }.lazy
      .map { |name, kind, extra| define(name, kind, extra, added) }.find(&:itself)
    names = test_case["defs"].map(&:first)
    puts problem ? "SKIP #{id} #{problem}" : judge(id, test_case["orig"], test_case["out"], names)
  rescue StandardError => error
    puts "SKIP #{id} cannot define its classes: #{line(error)}"
  ensure
    added.reverse_each { |owner, segment| owner.send(:remove_const, segment) }
  end
end
