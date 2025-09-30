import { useEffect } from "react";
import { useNavigate } from "react-router-dom";
import { Button } from "@/components/ui/button";
import { ArrowRight, Zap, Users, Target } from "lucide-react";

const Index = () => {
  const navigate = useNavigate();

  useEffect(() => {
    // Optional: Auto-redirect to dashboard if already logged in
    // Uncomment if you want this behavior
    // const checkAuth = async () => {
    //   const { data: { session } } = await supabase.auth.getSession();
    //   if (session) navigate("/dashboard");
    // };
    // checkAuth();
  }, [navigate]);

  const features = [
    {
      icon: Target,
      title: "Project Management",
      description: "Organize projects with kanban boards, deadlines, and priorities",
    },
    {
      icon: Users,
      title: "Team Collaboration",
      description: "Assign tasks, comment, and work together seamlessly",
    },
    {
      icon: Zap,
      title: "Real-time Updates",
      description: "Stay in sync with instant notifications and updates",
    },
  ];

  return (
    <div className="min-h-screen bg-background">
      {/* Hero Section */}
      <div className="relative overflow-hidden">
        <div className="absolute inset-0 bg-gradient-to-br from-primary/20 via-background to-secondary/20" />
        
        <div className="relative mx-auto max-w-7xl px-4 py-24 sm:px-6 lg:px-8">
          <div className="text-center animate-fade-in">
            <h1 className="text-5xl font-bold tracking-tight sm:text-6xl lg:text-7xl mb-6 glow-text">
              Meow Labs
            </h1>
            <p className="text-xl text-muted-foreground mb-8 max-w-2xl mx-auto">
              Project Management Platform untuk tim Meow Labs. 
              Kolaborasi lebih terstruktur, produktivitas meningkat.
            </p>
            <div className="flex gap-4 justify-center">
              <Button 
                size="lg" 
                onClick={() => navigate("/auth")}
                className="group gap-2"
              >
                Get Started
                <ArrowRight className="h-5 w-5 group-hover:translate-x-1 transition-transform" />
              </Button>
              <Button 
                size="lg" 
                variant="outline"
                onClick={() => navigate("/auth")}
              >
                Sign In
              </Button>
            </div>
          </div>
        </div>
      </div>

      {/* Features Section */}
      <div className="mx-auto max-w-7xl px-4 py-24 sm:px-6 lg:px-8">
        <div className="grid gap-8 md:grid-cols-3">
          {features.map((feature, index) => (
            <div
              key={feature.title}
              className="glass p-6 rounded-xl animate-fade-in"
              style={{ animationDelay: `${index * 150}ms` }}
            >
              <feature.icon className="h-12 w-12 text-primary mb-4" />
              <h3 className="text-xl font-semibold mb-2">{feature.title}</h3>
              <p className="text-muted-foreground">{feature.description}</p>
            </div>
          ))}
        </div>
      </div>

      {/* CTA Section */}
      <div className="mx-auto max-w-7xl px-4 py-16 sm:px-6 lg:px-8">
        <div className="glass rounded-2xl p-12 text-center">
          <h2 className="text-3xl font-bold mb-4">
            Ready to boost your team's productivity?
          </h2>
          <p className="text-muted-foreground mb-8 max-w-2xl mx-auto">
            Join Meow Labs project management platform and start organizing your projects today.
          </p>
          <Button 
            size="lg"
            onClick={() => navigate("/auth")}
            className="gap-2"
          >
            Start Free Today
            <ArrowRight className="h-5 w-5" />
          </Button>
        </div>
      </div>
    </div>
  );
};

export default Index;
