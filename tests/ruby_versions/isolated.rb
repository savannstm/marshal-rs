# One case per process, for what can crash or hang a Ruby, or depends on a fresh process. Ruby 1.8.1 syntax.
#
#   ruby isolated.rb huge <array|hash|string>          a container claiming 2^31-1 elements, with none there
#   ruby isolated.rb depth <levels> <array|hash|obj>   values nested that deep
#   ruby isolated.rb order [interned]                  the order of ivars in a dump, optionally after other symbols

$stdout.sync = true

def load_it(bytes)
  bytes = bytes.dup
  bytes.force_encoding("ASCII-8BIT") if bytes.respond_to?(:force_encoding)
  Marshal.load(bytes)
  puts "ok"
rescue Exception => e
  puts "!#{e.class}: #{e.message.to_s[0, 60]}"
end

case ARGV[0]
when "huge"
  tag = { "array" => "[", "hash" => "{", "string" => "\"" }[ARGV[1]]
  load_it("\004\010" + tag + "\004\377\377\377\177")
when "depth"
  levels = ARGV[1].to_i
  case ARGV[2]
  when "array" then load_it("\004\010" + "[\006" * levels + "0")
  when "hash" then load_it("\004\010" + "{\006i\000" * levels + "0")
  # The class and ivar names are links after the first level.
  when "obj" then load_it("\004\010o:\013Object\006:\007@a" + "o;\000\006;\006" * (levels - 1) + "0")
  end
when "order"
  (1..50).each { |i| "filler#{i}".to_sym } if ARGV[1] == "interned"
  class Plain; end
  object = Plain.new
  ["@a", "@b", "@c", "@d"].each { |name| object.instance_variable_set(name, 1) }
  puts Marshal.dump(object).scan(/@\w/).join(" ")
end
