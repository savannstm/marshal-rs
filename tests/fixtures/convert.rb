# Writes one value per file, built the same way on every Ruby, so `convert_to` has to turn one Ruby's dump into
# another's. Ruby 1.8.1 syntax.
#
#   ruby convert.rb <dir>
#
# `text_*` files hold nothing but ASCII and UTF-8 text, so they also convert from Ruby 1.8 to a later one. `new_*`
# files hold what only a later Ruby can say, and convert only towards the older ones.
GC.disable # 1.8.1 collects objects this script still uses
Dir.chdir(ARGV[0])
MODERN = "".respond_to?(:force_encoding)

def enc(bytes, encoding)
  s = bytes.dup
  s.force_encoding(encoding) if MODERN
  s
end
def u8(s) enc(s, "UTF-8") end
def bin(s) enc(s, "ASCII-8BIT") end

E_ACUTE = u8("\303\251")
# Ruby 1.8 takes a non-ASCII constant or instance variable name only in UTF-8 mode.
def in_utf8_mode
  return yield if MODERN
  kcode = $KCODE
  $KCODE = "u"
  yield
  $KCODE = kcode
end
in_utf8_mode do
  Object.const_set(u8("C\303\251"), Class.new)
  Object.const_set(u8("M\303\251"), Module.new)
  Object.const_set(u8("S\303\251"), Struct.new(E_ACUTE.to_sym))
end

class Plain; end
class Str2 < String; end
module Ext; end
class Um
  def marshal_dump; [1.5, 2]; end
end
class Ud
  def initialize(s); @s = s; end
  def _dump(l); @s; end
end

def regexp(source, encoding, flag)
  MODERN ? Regexp.new(enc(source, encoding)) : Regexp.new(source, nil, flag)
end

def write(name, value)
  File.open(name + ".bin", "wb") { |f| f.write(Marshal.dump(value)) }
end

write "text_strings", [u8("abc"), E_ACUTE, u8("")]
write "text_symbols", [:abc, E_ACUTE.to_sym, :abc, E_ACUTE.to_sym]
write "text_floats", [0.1, 1.0 / 3, 100.0, -12.5, 1e16, 1e17, 1.5e-9, 0.0001, 1e100, 123456789012345.0, -0.0, 1.0 / 0.0]
write "text_integers", [1, -(2**30), 2**30, 2**70, -(2**40)]
write "text_regexp", [Regexp.new(u8("ab")), Regexp.new(u8("ab"), Regexp::IGNORECASE | Regexp::MULTILINE)]
write "text_regexp_utf8", regexp("\303\251", "UTF-8", "u")
write "text_class", [Object.const_get(u8("C\303\251")), Object.const_get(u8("M\303\251")), Plain]
write "text_object", [Object.const_get(u8("C\303\251")).new, Object.const_get(u8("S\303\251")).new(1)]
object = Plain.new
in_utf8_mode { object.instance_variable_set(u8("@\303\251"), u8("x")) }
write "text_ivar_name", object
extended = Plain.new
extended.extend(Ext)
write "text_wrappers", [Str2.new(u8("x")), extended, Um.new, Ud.new(bin("\377"))]
hash = Hash.new(u8("d"))
hash[u8("k")] = 2.5
write "text_hash", hash
write "new_binary", [bin("\000\377"), bin("\377\376").to_sym, bin("\377\376").to_sym]
write "new_userdef_text", Ud.new(E_ACUTE)
def binary_regexp(source)
  Regexp.const_defined?(:NOENCODING) ? Regexp.new(bin(source), Regexp::NOENCODING) : Regexp.new(bin(source), nil, "n")
end
write "new_regexp_binary", [binary_regexp("\\xff"), binary_regexp("ab")]
write "new_regexp_japanese", [regexp("\244\242", "EUC-JP", "e"), regexp("\202\240", "Windows-31J", "s")]
if MODERN
  write "new_encodings", [enc("ab", "US-ASCII"), enc("\202\240", "Shift_JIS"), enc("\202\240", "Shift_JIS"),
                          enc("\202\240", "Shift_JIS").to_sym]
else
  write "new_encodings", ["ab", "\202\240", "\202\240", "\202\240".to_sym]
end
identity = {}
identity.compare_by_identity if identity.respond_to?(:compare_by_identity)
identity[1] = 2
write "new_identity", identity
puts "done"
