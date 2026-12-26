// The Interval. Coordinates are in units of one impression's height.
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <random>
#include <vector>

constexpr int W = 1920, H = 804;
struct Light {
    float ice = 0, fire = 0;
    Light operator+(Light b) const { return {ice+b.ice, fire+b.fire}; }
    Light operator*(float s) const { return {ice*s, fire*s}; }
};
struct Grain { float x,y,z,phase,power,clock; };
using Plate = std::vector<Light>;

float ease(float x) {
    x = std::clamp(x, 0.f, 1.f);
    return x*x*(3-2*x);
}

std::vector<Grain> impression(int seed, float offset) {
    std::mt19937 rng(seed);
    std::normal_distribution<float> noise;
    std::vector<Grain> dust;
    // Each strand has its own small orbit about a common ridge.
    for (int ring=1; ring<=36; ++ring) {
        float r = ring / 36.f;
        for (int thread=0; thread<8; ++thread) {
            float start = noise(rng)*3, clock = noise(rng);
            for (float a=-3.142f; a<3.142f; a+=.0018f/(r+.08f)) {
                float curl = start + 17*a + 2*std::sin(6*a+ring);
                float width = r+.004f*std::sin(curl)+.0018f*noise(rng);
                float y = .47f*width*std::cos(a);
                float x = .32f*width*std::sin(a);
                x += .041f*std::sin(9*y+2*r+seed)+.007f*std::sin(22*y+7*x);
                y += .043f*std::sin(8*x+seed)*r+.085f*(1-r);
                float z = .12f*r*r+.004f*std::cos(curl)+.001f*noise(rng);
                float power = std::exp(1.18f*noise(rng)) * (.07f+.93f*ease((1-r)*4));
                power *= .18f+ease(.5f+.5f*std::sin(31*a+ring+std::sin(13*a)*3));
                dust.push_back({x+offset,y,z,a+start,power,clock});
            }
        }
    }
    return dust;
}

void expose(Plate &p, float x, float y, float radius, Light flux) {
    int left = std::max(0,int(x-radius)), right = std::min(W-1,int(x+radius));
    float inv = 1/(radius*radius);
    for (int j=std::max(0,int(y-radius)); j<=std::min(H-1,int(y+radius)); ++j) {
        for (int i=left; i<=right; ++i) {
            float w = std::max(0.f,1-((x-i)*(x-i)+(y-j)*(y-j))*inv);
            p[j*W+i] = p[j*W+i]+flux*(w*w*inv);
        }
    }
}

void photograph(Plate &p, const std::vector<Grain> &dust, float t, float side) {
    float pull = ease((t-1)/12);
    float span = .013f*std::exp(4.52f*pull+.25f*ease((t-13)/4));
    float angle = 1.26f*(1-pull)-.14f, c = std::cos(angle), s = std::sin(angle);
    float tilt = 1.22f*(1-pull);
    float ct = std::cos(tilt), st = std::sin(tilt);
    float wave = .006f*std::exp(.43f*(t-2));
    float arrival = ease((t-13.3f-side*.42f)/1.9f);
    for (auto &g:dust) {
        float x = g.x-.039f*(1-pull), y = g.y-.085f*(1-pull);
        float u = c*x-s*y, v = s*x+c*y;
        float depth = st*v+ct*g.z;
        float distance = span+depth*.66f;
        if (distance < span*.23f) continue;
        float scale = H/distance;
        float px = W*.5f+scale*u, py = H*.5f-scale*(ct*v-st*g.z);
        if (px < -26 || px>W+26 || py < -26 || py>H+26) continue;
        float d = (std::hypot(x,y)-wave)/(.001f+wave*.1f);
        float red = std::exp(-d*d)*5+.035f;
        float pulse = .6f+.4f*std::sin(13*g.phase+t*(2+g.clock));
        float gain = g.power*(.09f+pulse*pulse)*(.013f+.00015f*scale);
        float radius = 1.55f+std::min(23.f, .061f*scale*std::abs(depth));
        Light light = {1,red};
        if (side) light = {.04f*arrival,arrival*(.4f+pulse)};
        expose(p,px,py,radius,light*gain);
    }
}

// Distant impressions keep time independently, even before they are visible.
void beyond(Plate &p, float t) {
    std::mt19937 rng(42);
    std::uniform_real_distribution<float> unit;
    for (int layer=0; layer<5; ++layer) {
        float size = 167.f*std::pow(.55f,layer);
        float gain = .19f/(1+layer);
        int count = int(1.5f*W*H/(size*size));
        for (int i=0; i<count; ++i) {
            float x = (unit(rng)-.5f)*W*1.2f;
            float y = (unit(rng)-.5f)*H*1.2f;
            float twist = unit(rng)*6.28f;
            float rise = ease((t-14.3f-layer*.3f-unit(rng)*.8f)/1.2f);
            for (int k=0; k<int(size*10); ++k) {
                float a = unit(rng)*6.28f, r = (1+k%11)/11.f;
                float v = r*.46f*std::cos(a);
                float u = r*.3f*std::sin(a)+.04f*std::sin(8*v+twist);
                float scale = 1-.05f*(t-15);
                float px = W*.5f+scale*(x+size*(u*std::cos(twist)-v*std::sin(twist)));
                float py = H*.5f+scale*(y+size*(v*std::cos(twist)+u*std::sin(twist)));
                expose(p,px,py,1.8f,Light{.5f,unit(rng)}*(gain*rise));
            }
        }
    }
}

// Separable diffusion around the brightest grains.
Plate diffuse(const Plate &p, int radius) {
    Plate temp(W*H), result(W*H);
    auto pass = [radius](const Plate &src, Plate &dst, int lines, int size, int stride, int step) {
        for (int line=0; line<lines; ++line) {
            Light sum;
            int base = line*step;
            for (int i=-radius; i<size; ++i) {
                if (i+radius<size) sum = sum+src[base+(i+radius)*stride];
                if (i>radius) sum = sum+src[base+(i-radius-1)*stride]*-1;
                if (i>=0) dst[base+i*stride] = sum*(1.f/(2*radius+1));
            }
        }
    };
    pass(p,temp,H,W,1,W);
    pass(temp,result,W,H,W,1);
    return result;
}

unsigned char print(float x) {
    x = std::max(0.f,x);
    return 2+252*x/(x+.55f);
}

int main(int argc, char **argv) {
    if (argc!=2) return 1;
    float t = std::atoi(argv[1])/24.f;
    Plate p(W*H);
    photograph(p,impression(1,0),t,0);
    if (t>14.3f) beyond(p,t);
    if (t>12.8f) {
        photograph(p,impression(4,-.91f),t,-1);
        photograph(p,impression(9,.93f),t,1);
    }
    auto haze = diffuse(diffuse(p,5),6);
    auto air = diffuse(diffuse(haze,34),37);
    float shutter = ease(t/.7f)*ease((18-t)/.8f);
    for (int i=0; i<W*H; ++i) {
        auto l = (p[i]+haze[i]*.48f+air[i]*.48f)*shutter;
        std::putchar(print(.57f*l.ice+1.8f*l.fire));
        std::putchar(print(.84f*l.ice+.115f*l.fire));
        std::putchar(print(l.ice+.024f*l.fire));
    }
    return std::ferror(stdout);
}
